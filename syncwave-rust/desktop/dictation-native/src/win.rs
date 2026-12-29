use serde::Deserialize;
use serde_json::{json, Value};
use std::{
    io::{self, BufRead, Write},
    mem,
    ptr::null_mut,
    sync::{
        atomic::{AtomicU64, Ordering},
        mpsc,
    },
    time::Duration,
};
use windows::core::Interface;
use windows::Win32::{
    System::Com::{
        CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER,
        COINIT_APARTMENTTHREADED,
    },
    UI::Accessibility::{
        CUIAutomation8, IUIAutomation, IUIAutomation2, UIA_DocumentControlTypeId,
        UIA_EditControlTypeId,
    },
};
use windows_sys::Win32::{
    Foundation::{CloseHandle, HANDLE, HWND, RECT},
    Security::{
        GetSidSubAuthority, GetSidSubAuthorityCount, GetTokenInformation, TokenIntegrityLevel,
        TOKEN_MANDATORY_LABEL, TOKEN_QUERY,
    },
    System::Threading::{
        GetCurrentProcess, OpenProcess, OpenProcessToken, PROCESS_QUERY_LIMITED_INFORMATION,
    },
    UI::{
        Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK},
        Controls::{EM_GETPASSWORDCHAR, EM_GETSEL, EM_REPLACESEL},
        HiDpi::{SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2},
        Input::KeyboardAndMouse::{
            GetAsyncKeyState, IsWindowEnabled, RegisterHotKey, UnregisterHotKey, MOD_ALT,
            MOD_CONTROL, MOD_NOREPEAT, MOD_SHIFT, MOD_WIN, VK_CONTROL, VK_ESCAPE, VK_LWIN, VK_MENU,
            VK_RWIN, VK_SHIFT,
        },
        WindowsAndMessaging::{
            DispatchMessageW, GetClassNameW, GetForegroundWindow, GetGUIThreadInfo,
            GetWindowLongPtrW, GetWindowRect, GetWindowThreadProcessId, IsWindowUnicode,
            PeekMessageW, SendMessageTimeoutW, TranslateMessage, ES_PASSWORD, ES_READONLY,
            EVENT_OBJECT_FOCUS, EVENT_SYSTEM_FOREGROUND, GUITHREADINFO, GUI_INMENUMODE, GWL_STYLE,
            MSG, PM_REMOVE, SMTO_ABORTIFHUNG, SMTO_ERRORONEXIT, WINEVENT_OUTOFCONTEXT, WM_GETTEXT,
            WM_GETTEXTLENGTH, WM_HOTKEY,
        },
    },
};

const MAX_CONTROL_TEXT: usize = 32_000;
const MAX_INPUT: usize = 12_000;
static FOCUS_GENERATION: AtomicU64 = AtomicU64::new(0);

#[derive(Deserialize)]
#[serde(tag = "operation", rename_all = "snake_case")]
enum Command {
    Bind {
        request: u32,
        id: i32,
        modifiers: u32,
        key: u32,
    },
    Unbind {
        id: i32,
    },
    Insert {
        target: u64,
        text: String,
    },
    Clear {
        target: u64,
    },
    Exit,
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Focus {
    window: HWND,
    control: HWND,
    process: u32,
}

#[derive(PartialEq, Eq)]
struct Snapshot {
    focus: Focus,
    selection: (u32, u32),
    value: Vec<u16>,
}

struct Trigger {
    id: u64,
    binding: Binding,
    generation: u64,
    focus: Focus,
    snapshot: Option<Snapshot>,
    released: bool,
}

#[derive(Clone, Copy)]
struct Binding {
    id: i32,
    modifiers: u32,
    key: u32,
}

unsafe extern "system" fn focus_changed(
    _: HWINEVENTHOOK,
    _: u32,
    _: HWND,
    _: i32,
    _: i32,
    _: u32,
    _: u32,
) {
    FOCUS_GENERATION.fetch_add(1, Ordering::Relaxed);
}

fn generation() -> u64 {
    FOCUS_GENERATION.load(Ordering::Relaxed)
}

fn focused() -> Option<Focus> {
    let window = unsafe { GetForegroundWindow() };
    if window.is_null() {
        return None;
    }
    let thread = unsafe { GetWindowThreadProcessId(window, null_mut()) };
    let mut info = GUITHREADINFO {
        cbSize: mem::size_of::<GUITHREADINFO>() as u32,
        ..Default::default()
    };
    if thread == 0
        || unsafe { GetGUIThreadInfo(thread, &mut info) } == 0
        || info.hwndFocus.is_null()
        || info.flags & GUI_INMENUMODE != 0
    {
        return None;
    }
    let mut process = 0;
    if unsafe { GetWindowThreadProcessId(info.hwndFocus, &mut process) } == 0 {
        return None;
    }
    Some(Focus {
        window,
        control: info.hwndFocus,
        process,
    })
}

fn message(window: HWND, kind: u32, wparam: usize, lparam: isize) -> Option<usize> {
    let mut result = 0;
    let sent = unsafe {
        SendMessageTimeoutW(
            window,
            kind,
            wparam,
            lparam,
            SMTO_ABORTIFHUNG | SMTO_ERRORONEXIT,
            35,
            &mut result,
        )
    };
    (sent != 0).then_some(result)
}

fn class_name(window: HWND) -> String {
    let mut buffer = [0u16; 128];
    let count = unsafe { GetClassNameW(window, buffer.as_mut_ptr(), buffer.len() as i32) };
    String::from_utf16_lossy(&buffer[..count.max(0) as usize])
}

fn edit_class(window: HWND) -> bool {
    let name = class_name(window).to_ascii_lowercase();
    // WinForms superclasses these edit controls and adds an application suffix.
    let base = name
        .strip_prefix("windowsforms10.")
        .and_then(|class| class.split_once(".app."))
        .map_or(name.as_str(), |(class, _)| class);
    matches!(
        base,
        "edit" | "richedit20w" | "richedit50w" | "richeditd2dpt"
    )
}

fn integrity(process: HANDLE) -> Option<u32> {
    let mut token = null_mut();
    if unsafe { OpenProcessToken(process, TOKEN_QUERY, &mut token) } == 0 {
        return None;
    }
    let level = (|| {
        let mut size = 0u32;
        unsafe {
            GetTokenInformation(token, TokenIntegrityLevel, null_mut(), 0, &mut size);
        }
        if size == 0 || size > 1024 {
            return None;
        }
        let mut buffer = vec![0usize; (size as usize).div_ceil(mem::size_of::<usize>())];
        if unsafe {
            GetTokenInformation(
                token,
                TokenIntegrityLevel,
                buffer.as_mut_ptr().cast(),
                size,
                &mut size,
            )
        } == 0
        {
            return None;
        }
        let label = unsafe { &*buffer.as_ptr().cast::<TOKEN_MANDATORY_LABEL>() };
        let count = unsafe { *GetSidSubAuthorityCount(label.Label.Sid) };
        if count == 0 {
            return None;
        }
        Some(unsafe { *GetSidSubAuthority(label.Label.Sid, u32::from(count - 1)) })
    })();
    unsafe {
        CloseHandle(token);
    }
    level
}

fn same_integrity(pid: u32) -> bool {
    let target = unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid) };
    if target.is_null() {
        return false;
    }
    let own = integrity(unsafe { GetCurrentProcess() });
    let peer = integrity(target);
    unsafe {
        CloseHandle(target);
    }
    own.is_some() && own == peer
}

fn allowed_target(focus: Focus, automation: &IUIAutomation) -> bool {
    if unsafe { IsWindowEnabled(focus.control) } == 0 || !same_integrity(focus.process) {
        return false;
    }
    let Ok(element) = (unsafe { automation.GetFocusedElement() }) else {
        return false;
    };
    let safe = unsafe {
        element
            .CurrentIsPassword()
            .is_ok_and(|is_password| !is_password.as_bool())
            && element
                .CurrentHasKeyboardFocus()
                .is_ok_and(|focused| focused.as_bool())
    };
    if !safe {
        return false;
    }
    if edit_class(focus.control) {
        let style = unsafe { GetWindowLongPtrW(focus.control, GWL_STYLE) } as i32;
        return style & (ES_PASSWORD | ES_READONLY) == 0
            && message(focus.control, EM_GETPASSWORDCHAR, 0, 0) == Some(0);
    }
    unsafe { element.CurrentControlType() }
        .is_ok_and(|kind| kind == UIA_EditControlTypeId || kind == UIA_DocumentControlTypeId)
}

fn snapshot(focus: Focus) -> Option<Snapshot> {
    if !edit_class(focus.control) || unsafe { IsWindowUnicode(focus.control) } == 0 {
        return None;
    }
    let length = message(focus.control, WM_GETTEXTLENGTH, 0, 0)?;
    if length > MAX_CONTROL_TEXT {
        return None;
    }
    let mut value = vec![0u16; length + 1];
    let copied = message(
        focus.control,
        WM_GETTEXT,
        value.len(),
        value.as_mut_ptr() as isize,
    )?;
    if copied != length {
        return None;
    }
    value.truncate(copied);
    let mut first = 0u32;
    let mut last = 0u32;
    message(
        focus.control,
        EM_GETSEL,
        (&mut first as *mut u32) as usize,
        (&mut last as *mut u32) as isize,
    )?;
    if first > last || last as usize > value.len() {
        return None;
    }
    Some(Snapshot {
        focus,
        selection: (first, last),
        value,
    })
}

fn commit(trigger: &Trigger, automation: &IUIAutomation, text: &str) -> &'static str {
    let Some(before) = &trigger.snapshot else {
        return "copy";
    };
    if text.chars().any(char::is_control) || text.is_empty() {
        return "copy";
    }
    let mut replacement: Vec<u16> = text.encode_utf16().collect();
    if replacement.len() > MAX_INPUT {
        return "copy";
    }
    let mut expected = before.value.clone();
    expected.splice(
        before.selection.0 as usize..before.selection.1 as usize,
        replacement.iter().copied(),
    );
    if expected.len() > MAX_CONTROL_TEXT
        || generation() != trigger.generation
        || focused() != Some(trigger.focus)
        || modifiers_down()
        || !allowed_target(trigger.focus, automation)
        || snapshot(trigger.focus).as_ref() != Some(before)
        || generation() != trigger.generation
        || focused() != Some(trigger.focus)
    {
        return "copy";
    }
    replacement.push(0);
    if message(
        trigger.focus.control,
        EM_REPLACESEL,
        1,
        replacement.as_ptr() as isize,
    )
    .is_none()
    {
        return "unknown";
    }
    match focused().and_then(snapshot) {
        Some(after) if after.focus == before.focus && after.value == expected => "inserted",
        _ => "unknown",
    }
}

fn down(key: u16) -> bool {
    (unsafe { GetAsyncKeyState(key.into()) }) < 0
}

fn modifiers_down() -> bool {
    [VK_CONTROL, VK_SHIFT, VK_MENU, VK_LWIN, VK_RWIN]
        .into_iter()
        .any(down)
}

fn held(binding: Binding) -> bool {
    down(binding.key as u16)
        && (binding.modifiers & MOD_CONTROL == 0 || down(VK_CONTROL))
        && (binding.modifiers & MOD_SHIFT == 0 || down(VK_SHIFT))
        && (binding.modifiers & MOD_ALT == 0 || down(VK_MENU))
        && (binding.modifiers & MOD_WIN == 0 || down(VK_LWIN) || down(VK_RWIN))
}

fn emit(output: &mut impl Write, value: Value) -> io::Result<()> {
    writeln!(output, "{value}")?;
    output.flush()
}

fn pump(mut consume: impl FnMut(i32)) {
    let mut message = MSG::default();
    while unsafe { PeekMessageW(&mut message, null_mut(), 0, 0, PM_REMOVE) } != 0 {
        if message.message == WM_HOTKEY {
            consume(message.wParam as i32);
        } else {
            unsafe {
                TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
    }
}

pub fn run() -> io::Result<()> {
    unsafe {
        SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) }
        .ok()
        .map_err(io::Error::other)?;
    let automation: IUIAutomation =
        unsafe { CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER) }
            .map_err(io::Error::other)?;
    {
        let options = automation
            .cast::<IUIAutomation2>()
            .map_err(io::Error::other)?;
        unsafe {
            options
                .SetConnectionTimeout(250)
                .map_err(io::Error::other)?;
            options
                .SetTransactionTimeout(250)
                .map_err(io::Error::other)?;
        }
    }
    let hooks = [EVENT_SYSTEM_FOREGROUND, EVENT_OBJECT_FOCUS].map(|event| unsafe {
        SetWinEventHook(
            event,
            event,
            null_mut(),
            Some(focus_changed),
            0,
            0,
            WINEVENT_OUTOFCONTEXT,
        )
    });
    if hooks.iter().any(|hook| hook.is_null()) {
        return Err(io::Error::other("Focus hook unavailable"));
    }
    let (tx, rx) = mpsc::sync_channel::<Command>(8);
    std::thread::spawn(move || {
        for line in io::stdin().lock().lines().map_while(Result::ok) {
            if line.len() <= 96_000 {
                if let Ok(message) = serde_json::from_str(&line) {
                    if tx.send(message).is_err() {
                        break;
                    }
                }
            }
        }
    });
    let mut bindings = Vec::<Binding>::new();
    let mut target: Option<Trigger> = None;
    let mut next_id = 0u64;
    let mut output = io::stdout().lock();
    emit(&mut output, json!({"type":"ready"}))?;
    loop {
        let mut events = Vec::new();
        pump(|event| events.push(event));
        for hotkey in events.drain(..) {
            let Some(binding) = bindings
                .iter()
                .find(|binding| binding.id == hotkey)
                .copied()
            else {
                continue;
            };
            if let Some(active) = &mut target {
                if active.released {
                    active.released = false;
                    emit(&mut output, json!({"type":"press","target":active.id}))?;
                }
                continue;
            }
            let Some(focus) = focused() else {
                continue;
            };
            let allowed = allowed_target(focus, &automation);
            let mut bounds = RECT::default();
            let located = unsafe { GetWindowRect(focus.window, &mut bounds) } != 0;
            let point = located.then(|| {
                [
                    (bounds.left + bounds.right) / 2,
                    (bounds.top + bounds.bottom) / 2,
                ]
            });
            let base = generation();
            let state = allowed.then(|| snapshot(focus)).flatten();
            pump(|_| {});
            if focused() != Some(focus) || generation() != base {
                continue;
            }
            next_id += 1;
            target = Some(Trigger {
                id: next_id,
                binding,
                generation: base,
                focus,
                snapshot: state,
                released: false,
            });
            emit(
                &mut output,
                json!({"type":"trigger","target":next_id,"allowed":allowed,"point":point}),
            )?;
        }
        if let Some(active) = &mut target {
            if !active.released && !held(active.binding) {
                active.released = true;
                emit(&mut output, json!({"type":"release","target":active.id}))?;
            }
            if active.released && down(VK_ESCAPE) && !modifiers_down() {
                let id = active.id;
                target = None;
                emit(&mut output, json!({"type":"cancel","target":id}))?;
            }
        }
        match rx.recv_timeout(Duration::from_millis(8)) {
            Ok(Command::Bind {
                request,
                id,
                modifiers,
                key,
            }) => {
                let valid = bindings.len() < 2
                    && id > 0
                    && !bindings.iter().any(|binding| binding.id == id)
                    && modifiers != 0
                    && modifiers & !(MOD_ALT | MOD_CONTROL | MOD_SHIFT | MOD_WIN) == 0
                    && (0x20..=0x87).contains(&key);
                let success = valid
                    && unsafe { RegisterHotKey(null_mut(), id, modifiers | MOD_NOREPEAT, key) }
                        != 0;
                if success {
                    bindings.push(Binding { id, modifiers, key });
                }
                emit(
                    &mut output,
                    json!({"type":"binding","request":request,"ok":success}),
                )?;
            }
            Ok(Command::Unbind { id }) => {
                unsafe {
                    UnregisterHotKey(null_mut(), id);
                }
                bindings.retain(|binding| binding.id != id);
            }
            Ok(Command::Insert { target: id, text }) => {
                if target.as_ref().is_some_and(|active| active.id == id) {
                    let active = target.take().expect("matched target");
                    let result = commit(&active, &automation, &text);
                    emit(
                        &mut output,
                        json!({"type":"insert","target":id,"result":result}),
                    )?;
                }
            }
            Ok(Command::Clear { target: id }) => {
                if target.as_ref().is_some_and(|active| active.id == id) {
                    target = None;
                }
            }
            Ok(Command::Exit) | Err(mpsc::RecvTimeoutError::Disconnected) => break,
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
    }
    for binding in bindings {
        unsafe {
            UnregisterHotKey(null_mut(), binding.id);
        }
    }
    for hook in hooks {
        unsafe {
            UnhookWinEvent(hook);
        }
    }
    drop(automation);
    unsafe {
        CoUninitialize();
    }
    Ok(())
}
