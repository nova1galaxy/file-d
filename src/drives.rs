use std::path::PathBuf;

pub fn list_available_roots() -> Vec<std::path::PathBuf> {
    #[cfg(windows)]
    {
        (b'A'..=b'Z')
            .map(|c| PathBuf::from(std::string::String::from_utf8_lossy(&[c]).as_ref()))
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
    let mut bytes = bytes;
    let mut unit = "";
    let mut value = 0.0;

    if bytes >= 1024 * 1024 * 1024 * 1024 {
        value = bytes as f64 / (1024.0 * 1024.0 * 1024.0 * 1024.0);
        unit = "To";
    } else if bytes >= 1024 * 1024 * 1024 {
        value = bytes as f64 / (1024.0 * 1024.0 * 1024.0);
        unit = "Go";
    } else if bytes >= 1024 * 1024 {
        value = bytes as f64 / (1024.0 * 1024.0);
        unit = "Mo";
    } else if bytes >= 1024 {
        value = bytes as f64 / 1024.0;
        unit = "Ko";
    } else {
        value = bytes as f64;
        unit = "o";
    }

    format!("{:.2} {}", value, unit)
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