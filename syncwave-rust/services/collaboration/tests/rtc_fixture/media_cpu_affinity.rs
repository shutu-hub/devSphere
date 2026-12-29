use std::{io, process::Child};

pub(crate) struct MediaCpuAffinity {
    pub(crate) nodes: [usize; 2],
    pub(crate) workers: Vec<usize>,
    control: Option<usize>,
}

impl MediaCpuAffinity {
    pub(crate) fn from_environment(workers: usize) -> Option<Self> {
        let nodes = std::env::var("SYNCWAVE_RTC_MEDIA_NODE_CPU_MASKS").ok();
        let loads = std::env::var("SYNCWAVE_RTC_MEDIA_WORKER_CPU_MASKS").ok();
        let control = std::env::var("SYNCWAVE_RTC_MEDIA_CONTROL_CPU_MASK").ok();
        let shared_nodes =
            std::env::var("SYNCWAVE_RTC_MEDIA_NODE_CPU_POOL_SHARED").as_deref() == Ok("true");
        let shared_workers =
            std::env::var("SYNCWAVE_RTC_MEDIA_WORKER_CPU_POOL_SHARED").as_deref() == Ok("true");
        match (nodes, loads, control) {
            (None, None, None) => None,
            (Some(nodes), Some(loads), control) => Some(
                Self::parse(
                    &nodes,
                    &loads,
                    control.as_deref(),
                    workers,
                    platform::available_mask().expect("read host processor affinity"),
                    shared_nodes,
                    shared_workers,
                )
                .expect("invalid media CPU masks"),
            ),
            _ => panic!("isolated media CPU fixture requires masks for both SFUs and all workers"),
        }
    }

    pub(crate) fn apply_control(&self) {
        if let Some(mask) = self.control {
            let actual =
                platform::set_current_and_verify(mask).expect("set RTC fixture control affinity");
            println!(
                "rtc_media_affinity role=control pid={} requested={mask:X} effective={actual:X}",
                std::process::id()
            );
        }
    }

    fn parse(
        nodes: &str,
        workers: &str,
        control: Option<&str>,
        worker_count: usize,
        allowed: usize,
        shared_nodes: bool,
        shared_workers: bool,
    ) -> Result<Self, &'static str> {
        fn masks(input: &str, count: usize) -> Result<Vec<usize>, &'static str> {
            let values = input
                .split(',')
                .map(|item| usize::from_str_radix(item, 16).map_err(|_| "invalid hexadecimal mask"))
                .collect::<Result<Vec<_>, _>>()?;
            if values.len() != count {
                return Err("mask count does not match process count");
            }
            Ok(values)
        }
        let nodes: [usize; 2] = masks(nodes, 2)?
            .try_into()
            .map_err(|_| "invalid node count")?;
        let workers = masks(workers, worker_count)?;
        let control = control
            .map(|value| usize::from_str_radix(value, 16).map_err(|_| "invalid control CPU mask"))
            .transpose()?;
        if shared_nodes && nodes[0] != nodes[1] {
            return Err("shared node pool requires the same mask for both SFUs");
        }
        if shared_workers
            && (workers.len() < 2 || workers.windows(2).any(|pair| pair[0] != pair[1]))
        {
            return Err("shared worker pool requires the same mask for all workers");
        }
        let node_masks = if shared_nodes {
            &nodes[..1]
        } else {
            nodes.as_slice()
        };
        let worker_masks = if shared_workers {
            &workers[..1]
        } else {
            workers.as_slice()
        };
        let mut used = 0usize;
        for &mask in node_masks.iter().chain(worker_masks).chain(&control) {
            if mask == 0 || mask & !allowed != 0 {
                return Err("mask is empty or outside the fixture's allowed processors");
            }
            if used & mask != 0 {
                return Err("media process masks overlap");
            }
            used |= mask;
        }
        Ok(Self {
            nodes,
            workers,
            control,
        })
    }
}

pub(crate) fn apply_to_child(child: &mut Child, mask: usize, role: &str) {
    match platform::set_and_verify(child, mask) {
        Ok(actual) => println!(
            "rtc_media_affinity role={role} pid={} requested={mask:X} effective={actual:X}",
            child.id()
        ),
        Err(error) => {
            let _ = child.kill();
            let _ = child.wait();
            panic!("could not set affinity for fixture {role}: {error}");
        }
    }
}

#[cfg(windows)]
mod platform {
    use super::*;
    use std::{ffi::c_void, os::windows::io::AsRawHandle};

    #[link(name = "kernel32")]
    unsafe extern "system" {
        fn GetCurrentProcess() -> *mut c_void;
        fn GetActiveProcessorGroupCount() -> u16;
        fn GetProcessAffinityMask(
            process: *mut c_void,
            process_mask: *mut usize,
            system_mask: *mut usize,
        ) -> i32;
        fn SetProcessAffinityMask(process: *mut c_void, process_mask: usize) -> i32;
    }

    fn effective(process: *mut c_void) -> io::Result<usize> {
        let mut mask = 0;
        let mut system = 0;
        if unsafe { GetProcessAffinityMask(process, &mut mask, &mut system) } == 0 {
            return Err(io::Error::last_os_error());
        }
        Ok(mask)
    }

    pub(super) fn available_mask() -> io::Result<usize> {
        if unsafe { GetActiveProcessorGroupCount() } != 1 {
            return Err(io::Error::new(
                io::ErrorKind::Unsupported,
                "fixture masks require one processor group",
            ));
        }
        effective(unsafe { GetCurrentProcess() })
    }

    pub(super) fn set_and_verify(child: &Child, mask: usize) -> io::Result<usize> {
        set_process_and_verify(child.as_raw_handle(), mask)
    }

    pub(super) fn set_current_and_verify(mask: usize) -> io::Result<usize> {
        set_process_and_verify(unsafe { GetCurrentProcess() }, mask)
    }

    fn set_process_and_verify(handle: *mut c_void, mask: usize) -> io::Result<usize> {
        if unsafe { SetProcessAffinityMask(handle, mask) } == 0 {
            return Err(io::Error::last_os_error());
        }
        let actual = effective(handle)?;
        if actual != mask {
            return Err(io::Error::other(format!(
                "requested {mask:X}, verified {actual:X}"
            )));
        }
        Ok(actual)
    }
}

#[cfg(not(windows))]
mod platform {
    use super::*;

    pub(super) fn available_mask() -> io::Result<usize> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "native Windows fixture required",
        ))
    }

    pub(super) fn set_and_verify(_: &Child, _: usize) -> io::Result<usize> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "native Windows fixture required",
        ))
    }

    pub(super) fn set_current_and_verify(_: usize) -> io::Result<usize> {
        Err(io::Error::new(
            io::ErrorKind::Unsupported,
            "native Windows fixture required",
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn masks_require_exact_counts_and_disjoint_allowed_processors() {
        let selected =
            MediaCpuAffinity::parse("3,C", "30,C0", Some("100"), 2, 0x1ff, false, false).unwrap();
        assert_eq!(selected.nodes, [3, 12]);
        assert_eq!(selected.workers, [48, 192]);
        assert_eq!(selected.control, Some(256));
        assert!(MediaCpuAffinity::parse("3,C", "1,20", None, 2, 0xff, false, false).is_err());
        assert!(MediaCpuAffinity::parse("3,C", "30,100", None, 2, 0xff, false, false).is_err());
        assert!(MediaCpuAffinity::parse("3,C", "30", None, 2, 0xff, false, false).is_err());
        assert!(MediaCpuAffinity::parse("3,C", "0,20", None, 2, 0xff, false, false).is_err());
        assert!(
            MediaCpuAffinity::parse("3,C", "30,C0", Some("20"), 2, 0xff, false, false).is_err()
        );
    }

    #[test]
    fn shared_sfu_pool_leaves_worker_and_control_masks_isolated() {
        let selected =
            MediaCpuAffinity::parse("F,F", "30,C0", Some("100"), 2, 0x1ff, true, false).unwrap();
        assert_eq!(selected.nodes, [15, 15]);
        assert!(
            MediaCpuAffinity::parse("F,F", "30,C0", Some("100"), 2, 0x1ff, false, false).is_err()
        );
        assert!(
            MediaCpuAffinity::parse("3,F", "30,C0", Some("100"), 2, 0x1ff, true, false).is_err()
        );
        assert!(
            MediaCpuAffinity::parse("F,F", "3,C0", Some("100"), 2, 0x1ff, true, false).is_err()
        );
        assert!(MediaCpuAffinity::parse("F,F", "30,C0", Some("8"), 2, 0x1ff, true, false).is_err());
    }

    #[test]
    fn shared_load_cpu_pool_requires_matching_masks_and_separate_sfu_and_control() {
        let selected =
            MediaCpuAffinity::parse("F,F", "F0,F0", Some("100"), 2, 0x1ff, true, true).unwrap();
        assert_eq!(selected.workers, [0xf0, 0xf0]);
        assert!(
            MediaCpuAffinity::parse("F,F", "F0,30", Some("100"), 2, 0x1ff, true, true).is_err()
        );
        assert!(
            MediaCpuAffinity::parse("F,F", "F1,F1", Some("100"), 2, 0x1ff, true, true).is_err()
        );
        assert!(MediaCpuAffinity::parse("F,F", "F0,F0", Some("20"), 2, 0x1ff, true, true).is_err());
        assert!(
            MediaCpuAffinity::parse("F,F", "F0,F0", Some("100"), 2, 0x1ff, true, false).is_err()
        );
    }

    #[cfg(windows)]
    #[test]
    fn windows_roundtrip_confines_only_the_spawned_process() {
        let before = platform::available_mask().unwrap();
        assert_ne!(before, 0);
        let lowest = 1usize << before.trailing_zeros();
        let mut child = std::process::Command::new("pwsh.exe")
            .args(["-NoProfile", "-Command", "Start-Sleep -Seconds 3"])
            .spawn()
            .unwrap();
        let result = platform::set_and_verify(&child, lowest);
        let _ = child.kill();
        let _ = child.wait();
        assert_eq!(result.unwrap(), lowest);
        assert_eq!(platform::available_mask().unwrap(), before);
    }
}
