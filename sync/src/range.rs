//! HTTP byte ranges. Only a single range is supported, which is all that players use.

/// What to send for a `Range` header.
#[derive(Debug, PartialEq, Eq)]
pub enum Part {
    Whole,
    /// First byte and the byte after the last.
    Range(u64, u64),
    /// The range lies outside the file.
    Unsatisfiable,
}

pub fn parse(header: Option<&str>, size: u64) -> Part {
    let Some((first, last)) = header.and_then(|h| h.strip_prefix("bytes=")).and_then(|r| r.split_once('-'))
    else {
        return Part::Whole;
    };
    match (first.parse::<u64>(), last.parse::<u64>()) {
        (Ok(first), Ok(last)) if first <= last && first < size => Part::Range(first, last.min(size - 1) + 1),
        (Ok(first), Err(_)) if last.is_empty() && first < size => Part::Range(first, size),
        (Err(_), Ok(count)) if first.is_empty() && count > 0 && size > 0 => {
            Part::Range(size.saturating_sub(count), size)
        }
        (Ok(first), _) if first >= size && (last.is_empty() || last.parse::<u64>().is_ok()) => {
            Part::Unsatisfiable
        }
        (Err(_), Ok(_)) if first.is_empty() => Part::Unsatisfiable,
        // A header that makes no sense is ignored, as HTTP asks for.
        _ => Part::Whole,
    }
}

/// First byte and the byte after the last, from a `Content-Range` header.
pub fn parse_content_range(header: &str) -> Option<(u64, u64)> {
    let (range, _size) = header.strip_prefix("bytes ")?.split_once('/')?;
    let (first, last) = range.split_once('-')?;
    let (first, last): (u64, u64) = (first.parse().ok()?, last.parse().ok()?);
    (first <= last).then_some((first, last.checked_add(1)?))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn follows_http() {
        let part = |h| parse(Some(h), 100);
        assert_eq!(parse(None, 100), Part::Whole);
        assert_eq!(part("bytes=0-"), Part::Range(0, 100));
        assert_eq!(part("bytes=10-19"), Part::Range(10, 20));
        assert_eq!(part("bytes=99-500"), Part::Range(99, 100));
        assert_eq!(part("bytes=-5"), Part::Range(95, 100));
        assert_eq!(part("bytes=-500"), Part::Range(0, 100));
        assert_eq!(part("bytes=100-"), Part::Unsatisfiable);
        assert_eq!(part("bytes=-0"), Part::Unsatisfiable);
        for ignored in ["bytes=20-10", "bytes=a-b", "bytes=0-1,5-6", "items=0-1", "bytes=5"] {
            assert_eq!(part(ignored), Part::Whole, "{ignored}");
        }
        assert_eq!(parse(Some("bytes=0-"), 0), Part::Unsatisfiable);
        assert_eq!(parse_content_range("bytes 10-19/100"), Some((10, 20)));
        assert_eq!(parse_content_range("bytes */100"), None);
    }
}
