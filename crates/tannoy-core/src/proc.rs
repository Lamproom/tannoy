//! Finding waybar to signal its image module, from `/proc` (no `pkill`).

use std::path::Path;

/// Whether a `/proc/<pid>/status` says the process catches `signal`. A
/// real-time signal kills a process that has no handler for it, so the
/// daemon only signals a waybar that has installed one.
pub fn catches(status: &str, signal: i32) -> bool {
    if signal < 1 {
        return false;
    }
    let Some(mask) = status
        .lines()
        .find_map(|l| l.strip_prefix("SigCgt:"))
        .map(str::trim)
    else {
        return false;
    };
    let Ok(bits) = u64::from_str_radix(mask, 16) else {
        return false;
    };
    bits & (1u64 << (signal - 1)) != 0
}

/// The process's uid from `/proc/<pid>/status`.
pub fn uid(status: &str) -> Option<u32> {
    status
        .lines()
        .find_map(|l| l.strip_prefix("Uid:"))?
        .split_whitespace()
        .next()?
        .parse()
        .ok()
}

/// The names of the processes that started `pid`, its parent first, a few
/// steps up (a shell may sit between a bar and its module).
pub fn ancestors(proc_root: &Path, pid: u32) -> Vec<String> {
    let field = |pid: u32, key: &str| {
        let status = std::fs::read_to_string(proc_root.join(pid.to_string()).join("status"));
        status
            .ok()?
            .lines()
            .find_map(|l| l.strip_prefix(key).map(|v| v.trim().to_string()))
    };
    let mut out = vec![];
    let mut pid = pid;
    for _ in 0..3 {
        let Some(parent) = field(pid, "PPid:").and_then(|p| p.parse().ok()) else {
            break;
        };
        let Some(name) = field(parent, "Name:") else {
            break;
        };
        out.push(name);
        pid = parent;
    }
    out
}

/// Pids of `name` processes owned by `owner`, with their status text.
pub fn find(proc_root: &Path, name: &str, owner: u32) -> Vec<(i32, String)> {
    let Ok(rd) = std::fs::read_dir(proc_root) else {
        return vec![];
    };
    rd.flatten()
        .filter_map(|e| {
            let pid: i32 = e.file_name().to_str()?.parse().ok()?;
            let comm = std::fs::read_to_string(e.path().join("comm")).ok()?;
            if comm.trim() != name {
                return None;
            }
            let status = std::fs::read_to_string(e.path().join("status")).ok()?;
            (uid(&status) == Some(owner)).then_some((pid, status))
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    // From a running waybar 0.16: it catches SIGRTMIN+1 (35) through 64,
    // but not SIGRTMIN (34) itself.
    const WAYBAR: &str = "Name:\twaybar\nUmask:\t0022\nState:\tS (sleeping)\nUid:\t1000\t1000\t1000\t1000\nSigQ:\t0/247364\nSigPnd:\t0000000000000000\nSigBlk:\t0000000000000000\nSigIgn:\t0000000000001000\nSigCgt:\tfffffffd00010a02\n";

    #[test]
    fn walks_up_to_whoever_started_it() {
        let root = std::env::temp_dir().join(format!("tannoy-proc-{}", std::process::id()));
        for (pid, name, parent) in [(9, "tannoy", 8), (8, "sh", 7), (7, "gantry-bar", 1)] {
            let dir = root.join(pid.to_string());
            std::fs::create_dir_all(&dir).unwrap();
            let status = format!("Name:\t{name}\nPid:\t{pid}\nPPid:\t{parent}\n");
            std::fs::write(dir.join("status"), status).unwrap();
        }
        assert_eq!(ancestors(&root, 9), ["sh", "gantry-bar"]);
        assert!(ancestors(&root, 5).is_empty());
        let _ = std::fs::remove_dir_all(&root);
    }

    #[test]
    fn reads_the_handler_mask() {
        assert!(catches(WAYBAR, 34 + 12));
        assert!(catches(WAYBAR, 64));
        assert!(!catches(WAYBAR, 34));
        assert!(catches(WAYBAR, 35));
        assert!(!catches("SigCgt:\t0000000000000000\n", 46));
        assert!(!catches("", 46));
        assert_eq!(uid(WAYBAR), Some(1000));
    }
}
