use std::path::PathBuf;

pub fn list_available_roots() -> Vec<PathBuf> {
    #[cfg(windows)]
    {
        (b'A'..=b'Z')
            .map(|c| PathBuf::from(format!("{}:\\", c as char)))
            .filter(|p| p.exists())
            .collect()
    }
    #[cfg(not(windows))]
    {
        let mut roots = vec![PathBuf::from("/")];
        if let Some(home) = std::env::var_os("HOME") {
            let home_path = PathBuf::from(home);
            if home_path.exists() && !roots.contains(&home_path) {
                roots.push(home_path);
            }
        }
        roots
    }
}

pub fn format_bytes(bytes: u64) -> String {
    const KO: u64 = 1024;
    const MO: u64 = KO * 1024;
    const GO: u64 = MO * 1024;
    const TO: u64 = GO * 1024;

    let (value, unit) = if bytes >= TO {
        (bytes as f64 / TO as f64, "To")
    } else if bytes >= GO {
        (bytes as f64 / GO as f64, "Go")
    } else if bytes >= MO {
        (bytes as f64 / MO as f64, "Mo")
    } else if bytes >= KO {
        (bytes as f64 / KO as f64, "Ko")
    } else {
        (bytes as f64, "o")
    };

    format!("{value:.2} {unit}")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_format_bytes() {
        assert_eq!(format_bytes(0), "0.00 o");
        assert_eq!(format_bytes(1023), "1023.00 o");
        assert_eq!(format_bytes(1024), "1.00 Ko");
        assert_eq!(format_bytes(1025), "1.00 Ko");
        assert_eq!(format_bytes(1048576), "1.00 Mo");
        assert_eq!(format_bytes(1073741824), "1.00 Go");
        assert_eq!(format_bytes(1099511627776), "1.00 To");
    }

    #[test]
    fn test_list_available_roots() {
        let roots = list_available_roots();
        assert!(!roots.is_empty(), "At least one root should be available");
    }
}
