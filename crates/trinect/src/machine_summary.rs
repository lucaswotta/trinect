//! The summary of the machine a session's SSH login reaches: host name,
//! uptime and use of the root disk, read once on its own channel.

/// POSIX commands found on Linux, BSD, macOS and BusyBox; `LC_ALL=C` keeps
/// the words `up`, `user` and `load` the parser looks for.
pub const COMMAND: &str = "LC_ALL=C; export LC_ALL; hostname; uptime; df -hP /"; // shell

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MachineSummary {
    pub host: String,
    pub uptime_minutes: u64,
    /// Use of the root file system: "43%" of "20G".
    pub disk_used: String,
    pub disk_size: String,
    /// What the commands wrote, for the hint.
    pub output: String,
}

impl MachineSummary {
    /// The output of `COMMAND`; `None` when a piece is missing, as on a
    /// server whose shell is not POSIX.
    pub fn parse(output: &str) -> Option<Self> {
        let mut lines = output.lines().map(str::trim).filter(|line| !line.is_empty());
        let host = lines.next()?.to_owned();
        let uptime_minutes = lines.clone().find_map(uptime_of)?;
        // `df -P` puts each file system on one line: the last is `/`.
        let disk = lines.next_back()?;
        let fields: Vec<&str> = disk.split_whitespace().collect();
        let (disk_size, disk_used) = match fields.as_slice() {
            [_, size, _, _, used, ..] if used.ends_with('%') => ((*size).to_owned(), (*used).to_owned()),
            _ => return None,
        };
        Some(Self { host, uptime_minutes, disk_used, disk_size, output: output.trim().to_owned() })
    }

    /// "3 d 2 h", "2 h 11 min" or "12 min": units both languages read.
    pub fn uptime_text(&self) -> String {
        let (days, hours, minutes) =
            (self.uptime_minutes / (24 * 60), self.uptime_minutes / 60 % 24, self.uptime_minutes % 60);
        match (days, hours) {
            (0, 0) => format!("{minutes} min"),
            (0, _) => format!("{hours} h {minutes} min"),
            _ => format!("{days} d {hours} h"),
        }
    }
}

/// Minutes up from " 14:32:01 up 3 days,  2:11,  1 user,  load average:
/// 0.00"; BusyBox leaves out the users, BSD writes "2 hrs" and "5 mins".
fn uptime_of(line: &str) -> Option<u64> {
    let (_, after) = line.split_once(" up ")?;
    let mut minutes = None;
    for part in after.split(',').map(str::trim) {
        if part.contains("user") || part.starts_with("load") {
            break;
        }
        let add = match part.split_once(':') {
            Some((hours, mins)) => hours.parse::<u64>().ok()? * 60 + mins.parse::<u64>().ok()?,
            None => {
                let (count, unit) = part.split_once(' ')?;
                let count: u64 = count.parse().ok()?;
                match unit.trim() {
                    unit if unit.starts_with("day") => count * 24 * 60,
                    unit if unit.starts_with("hr") || unit.starts_with("hour") => count * 60,
                    unit if unit.starts_with("min") => count,
                    unit if unit.starts_with("sec") => 0,
                    _ => return None,
                }
            }
        };
        *minutes.get_or_insert(0) += add;
    }
    minutes
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_linux_and_busybox_output() {
        let linux = "web117\n 14:32:01 up 3 days,  2:11,  1 user,  load average: 0.00, 0.01, 0.05\n\
                     Filesystem      Size  Used Avail Use% Mounted on\n\
                     /dev/sda1        20G  8.1G   11G  43% /\n";
        let summary = MachineSummary::parse(linux).unwrap();
        assert_eq!(summary.host, "web117");
        assert_eq!(summary.uptime_minutes, (3 * 24 + 2) * 60 + 11);
        assert_eq!(summary.uptime_text(), "3 d 2 h");
        assert_eq!((summary.disk_used.as_str(), summary.disk_size.as_str()), ("43%", "20G"));
        assert!(summary.output.starts_with("web117\n"));

        let busybox = "pdv301\n 09:00:00 up 12 min,  load average: 0.10, 0.20, 0.30\n\
                       Filesystem                Size      Used Available Capacity Mounted on\n\
                       /dev/root                 7.2G      2.0G      4.9G  29% /\n";
        let summary = MachineSummary::parse(busybox).unwrap();
        assert_eq!(summary.uptime_text(), "12 min");
        assert_eq!(uptime_of("10:00AM  up 2 hrs, 3 users, load averages: 1.0"), Some(120));
        assert_eq!(uptime_of(" 10:00:00 up  1:05,  0 users"), Some(65));
        assert_eq!(summary.disk_used, "29%");
    }

    #[test]
    fn output_without_the_pieces_is_no_summary() {
        assert_eq!(MachineSummary::parse(""), None);
        assert_eq!(MachineSummary::parse("WIN-SRV\r\n'uptime' is not recognized\r\n"), None);
        assert_eq!(MachineSummary::parse("host\n 10:00 up 1 day, 1 user\ndf: not found\n"), None);
    }
}
