//! 메뉴 텍스트 포맷 도우미.

/// "████░░░░" 형태의 진행 막대.
pub fn bar(pct: f64, width: usize) -> String {
    let filled = ((pct.clamp(0.0, 100.0) / 100.0 * width as f64).round() as usize).min(width);
    "█".repeat(filled) + &"░".repeat(width - filled)
}

/// 왼쪽 정렬 라벨 (Python `f"{label:<9}"`).
pub fn label(s: &str) -> String {
    format!("{s:<9}")
}

/// 문자 단위로 잘라서 `width` 칸에 왼쪽 정렬.
pub fn truncate_pad(s: &str, max_chars: usize, width: usize) -> String {
    let t: String = s.chars().take(max_chars).collect();
    format!("{t:<width$}")
}

/// 천 단위 구분 기호 (Python `f"{n:,}"`).
pub fn thousands(n: u64) -> String {
    let s = n.to_string();
    let mut out = String::with_capacity(s.len() + s.len() / 3);
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

pub fn rate(kb: f64) -> String {
    if kb >= 1024.0 {
        format!("{:.1} MB/s", kb / 1024.0)
    } else {
        format!("{kb:.0} KB/s")
    }
}

/// 숫자 폭 공백(U+2007)으로 왼쪽을 채워 글자 수를 맞춘다.
/// 숫자 고정폭 글꼴에서 값이 바뀌어도 폭이 유지되어 메뉴 막대 아이콘들이 흔들리지 않는다.
pub fn pad_figure(s: &str, width: usize) -> String {
    let n = s.chars().count();
    let mut out: String = std::iter::repeat('\u{2007}').take(width.saturating_sub(n)).collect();
    out.push_str(s);
    out
}

/// 메뉴 막대용 짧은 속도 표기 (KB/s 입력): "0K", "35K", "1.2M", "12M"
pub fn compact_rate(kb: f64) -> String {
    let kb = kb.max(0.0);
    if kb >= 10.0 * 1024.0 {
        format!("{:.0}M", kb / 1024.0)
    } else if kb >= 1000.0 {
        format!("{:.1}M", kb / 1024.0)
    } else {
        format!("{kb:.0}K")
    }
}

/// 애니메이션 프레임 간격(초): 부하가 높을수록 빠르게 달린다.
pub fn animation_interval(load_pct: f64) -> f64 {
    match load_pct {
        l if l >= 80.0 => 0.03,
        l if l >= 60.0 => 0.06,
        l if l >= 40.0 => 0.12,
        l if l >= 20.0 => 0.25,
        _ => 0.5,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bar_widths() {
        assert_eq!(bar(0.0, 8), "░░░░░░░░");
        assert_eq!(bar(50.0, 8), "████░░░░");
        assert_eq!(bar(150.0, 8), "████████");
    }

    #[test]
    fn thousands_sep() {
        assert_eq!(thousands(0), "0");
        assert_eq!(thousands(999), "999");
        assert_eq!(thousands(4096), "4,096");
        assert_eq!(thousands(131072), "131,072");
        assert_eq!(thousands(1234567), "1,234,567");
    }

    #[test]
    fn truncation() {
        assert_eq!(truncate_pad("abc", 18, 5), "abc  ");
        assert_eq!(truncate_pad("abcdefghij", 3, 4), "abc ");
    }

    #[test]
    fn compact_rates() {
        assert_eq!(compact_rate(0.0), "0K");
        assert_eq!(compact_rate(35.4), "35K");
        assert_eq!(compact_rate(1536.0), "1.5M");
        assert_eq!(compact_rate(20480.0), "20M");
        assert_eq!(compact_rate(-3.0), "0K");
    }

    #[test]
    fn figure_padding() {
        assert_eq!(pad_figure("5%", 4), "\u{2007}\u{2007}5%");
        assert_eq!(pad_figure("100%", 4), "100%");
        assert_eq!(pad_figure("12345", 4), "12345");
    }
}
