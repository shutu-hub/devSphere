param([string]$Kind)
$ErrorActionPreference='Stop'
Add-Type -AssemblyName System.Windows.Forms
Add-Type @'
using System;
using System.Runtime.InteropServices;
public static class DictationFixtureWindow {
    [DllImport("user32.dll")] public static extern IntPtr GetForegroundWindow();
    [DllImport("user32.dll")] public static extern bool SetForegroundWindow(IntPtr hwnd);
}
'@
$form=[Windows.Forms.Form]::new()
$form.Text='Syncwave dictation isolated test control'
$form.Width=500
$form.Height=170
$form.TopMost=$true
$control=if($Kind -eq 'RichEdit'){[Windows.Forms.RichTextBox]::new()}else{[Windows.Forms.TextBox]::new()}
$control.Text='prefix replace suffix'
$control.SetBounds(20,20,420,35)
if($Kind -eq 'Password'){$control.UseSystemPasswordChar=$true}
$other=[Windows.Forms.TextBox]::new()
$other.SetBounds(20,65,420,30)
$form.Controls.Add($control)
$form.Controls.Add($other)
$first=[Windows.Forms.Timer]::new()
$first.Interval=350
$script:focusAttempts=0
$first.Add_Tick({
  if([DictationFixtureWindow]::GetForegroundWindow() -ne $form.Handle){
    $script:focusAttempts+=1
    if($script:focusAttempts -lt 5){
      [void][DictationFixtureWindow]::SetForegroundWindow($form.Handle)
      $form.Activate()
      return
    }
    $first.Stop()
    [Console]::WriteLine('focus-unavailable')
    $form.Close()
    return
  }
  $first.Stop()
  [void]$control.Focus()
  $control.Select(7,7)
  [Windows.Forms.SendKeys]::SendWait('^%{F9}')
  if($Kind -eq 'Switch'){$switcher.Start()}
  if($Kind -eq 'Dictation'){$stopDictation.Start()}
})
$switcher=[Windows.Forms.Timer]::new()
$switcher.Interval=580
$switcher.Add_Tick({$switcher.Stop();[void]$other.Focus()})
$stopDictation=[Windows.Forms.Timer]::new()
$stopDictation.Interval=7600
$stopDictation.Add_Tick({
  $stopDictation.Stop()
  if([DictationFixtureWindow]::GetForegroundWindow() -eq $form.Handle){
    [Windows.Forms.SendKeys]::SendWait('^%{F9}')
  } else {
    [Console]::WriteLine('dictation-lost-focus')
    $form.Close()
  }
})
$deadline=[Windows.Forms.Timer]::new()
$deadline.Interval=if($Kind -eq 'Dictation'){18000}else{4500}
$deadline.Add_Tick({$deadline.Stop();[Console]::WriteLine('unchanged');$form.Close()})
$finishTimer=[Windows.Forms.Timer]::new()
$finishTimer.Interval=500
$finishTimer.Add_Tick({$finishTimer.Stop();$form.Close()})
$control.Add_TextChanged({
  if($control.Text -eq 'prefix syncwave suffix' -or ($Kind -eq 'Dictation' -and $control.Text -match '^prefix .*[\u3400-\u9fff].* suffix$')){
    [Console]::WriteLine('changed')
  }
  else{[Console]::WriteLine('unexpected-edit')}
  $deadline.Stop();$finishTimer.Start()
})
$form.Add_Shown({
  [void][DictationFixtureWindow]::SetForegroundWindow($form.Handle)
  $form.Activate()
  [void]$control.Focus()
  $first.Start()
  $deadline.Start()
})
[Windows.Forms.Application]::Run($form)
