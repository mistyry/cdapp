#[derive(Debug, Clone, Copy)]
pub(crate) struct Res {
    pub(crate) rss_mb: f64,
    pub(crate) cpu_s: f64,
    pub(crate) threads: u64,
    pub(crate) fds: u64,
}

#[allow(clippy::cast_precision_loss)]
pub(crate) fn res() -> Res {
    let cpu_s = cpu_seconds();
    let (rss_mb, threads) = task_info();
    let fds = std::fs::read_dir("/dev/fd").map_or(0, |d| d.count() as u64);
    Res {
        rss_mb,
        cpu_s,
        threads,
        fds,
    }
}

#[cfg(unix)]
#[allow(clippy::cast_precision_loss)]
fn cpu_seconds() -> f64 {
    unsafe {
        let mut u: libc::rusage = std::mem::zeroed();
        libc::getrusage(libc::RUSAGE_SELF, &raw mut u);
        let t = |v: libc::timeval| v.tv_sec as f64 + f64::from(v.tv_usec) / 1e6;
        t(u.ru_utime) + t(u.ru_stime)
    }
}

#[cfg(windows)]
#[allow(clippy::cast_precision_loss)]
fn cpu_seconds() -> f64 {
    use windows::Win32::Foundation::FILETIME;
    use windows::Win32::System::Threading::{GetCurrentProcess, GetProcessTimes};
    let mut t = [FILETIME::default(); 4];
    let [created, exited, kernel, user] = &mut t;
    if unsafe { GetProcessTimes(GetCurrentProcess(), created, exited, kernel, user) }.is_err() {
        return 0.0;
    }
    let ticks = |f: &FILETIME| (u64::from(f.dwHighDateTime) << 32) | u64::from(f.dwLowDateTime);
    (ticks(&t[2]) + ticks(&t[3])) as f64 / 1e7
}

#[cfg(target_os = "macos")]
#[allow(clippy::cast_precision_loss)]
fn task_info() -> (f64, u64) {
    unsafe {
        let mut info: libc::proc_taskinfo = std::mem::zeroed();
        let size = i32::try_from(std::mem::size_of::<libc::proc_taskinfo>()).unwrap_or(0);
        let n = libc::proc_pidinfo(
            libc::getpid(),
            libc::PROC_PIDTASKINFO,
            0,
            (&raw mut info).cast(),
            size,
        );
        if n != size {
            return (0.0, 0);
        }
        (
            info.pti_resident_size as f64 / 1_048_576.0,
            u64::try_from(info.pti_threadnum).unwrap_or(0),
        )
    }
}

#[cfg(not(target_os = "macos"))]
#[allow(clippy::cast_precision_loss)]
fn task_info() -> (f64, u64) {
    let s = std::fs::read_to_string("/proc/self/status").unwrap_or_default();
    let field = |k: &str| {
        s.lines()
            .find(|l| l.starts_with(k))
            .and_then(|l| l.split_whitespace().nth(1))
            .and_then(|v| v.parse::<u64>().ok())
            .unwrap_or(0)
    };
    (field("VmRSS:") as f64 / 1024.0, field("Threads:"))
}

pub(crate) fn alive_tasks() -> usize {
    let tauri::async_runtime::RuntimeHandle::Tokio(h) = tauri::async_runtime::handle();
    h.metrics().num_alive_tasks()
}

#[allow(clippy::cast_precision_loss)]
pub(crate) fn slope(y: &[f64]) -> f64 {
    let n = y.len() as f64;
    if n < 2.0 {
        return 0.0;
    }
    let mx = (n - 1.0) / 2.0;
    let my = y.iter().sum::<f64>() / n;
    let (mut num, mut den) = (0.0, 0.0);
    for (i, v) in y.iter().enumerate() {
        let dx = i as f64 - mx;
        num += dx * (v - my);
        den += dx * dx;
    }
    num / den
}
