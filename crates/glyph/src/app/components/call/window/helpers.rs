pub fn format_duration(seconds: u64) -> String {
    let mins = seconds / 60;
    let secs = seconds % 60;
    if mins < 60 {
        format!("{mins:02}:{secs:02}")
    } else {
        let hours = mins / 60;
        let mins = mins % 60;
        format!("{hours:02}:{mins:02}:{secs:02}")
    }
}

pub fn extract_initials(name: &str) -> String {
    let mut initials = String::new();
    let parts: Vec<&str> = name.split_whitespace().collect();
    if parts.len() >= 2 {
        if let Some(c) = parts[0].chars().next() {
            initials.push(c);
        }
        if let Some(c) = parts[1].chars().next() {
            initials.push(c);
        }
    } else if let Some(first) = parts.first() {
        for c in first.chars().take(2) {
            initials.push(c);
        }
    }
    if initials.is_empty() {
        initials = "?".into();
    }
    initials.to_uppercase()
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    #[test]
    pub fn test_format_duration() {
        assert_eq!(format_duration(0), "00:00");
        assert_eq!(format_duration(9), "00:09");
        assert_eq!(format_duration(59), "00:59");
        assert_eq!(format_duration(60), "01:00");
        assert_eq!(format_duration(75), "01:15");
        assert_eq!(format_duration(3599), "59:59");
        assert_eq!(format_duration(3600), "01:00:00");
        assert_eq!(format_duration(3665), "01:01:05");
    }

    #[test]
    pub fn test_extract_initials() {
        assert_eq!(extract_initials("Иван Иванов"), "ИИ");
        assert_eq!(extract_initials("Alice"), "AL");
        assert_eq!(extract_initials("Bob"), "BO");
        assert_eq!(extract_initials("John Smith Doe"), "JS");
        assert_eq!(extract_initials(""), "?");
        assert_eq!(extract_initials("   "), "?");
    }
}
