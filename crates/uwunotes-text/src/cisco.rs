//! Recognising a Cisco IOS / IOS-XE / NX-OS configuration by its content, so
//! `router.cfg`, `sw01.txt` and a pasted note get IOS colouring too.

use regex::RegexSet;
use std::sync::LazyLock;

/// Only the start is looked at; a guess must stay cheap.
const SCAN_BYTES: usize = 16_000;

/// The first two (`hostname`, `interface`) are the anchors one of which must be there.
static SIGNS: LazyLock<RegexSet> = LazyLock::new(|| {
    RegexSet::new([
        r"^hostname \S+$",
        r"^interface \S+",
        r"^ ?(?:ip address|switchport|shutdown|no shutdown|description )",
        r"^router (?:ospf|bgp|eigrp|rip|isis)\b",
        r"^line (?:con|vty|aux)\b",
        r"^(?:ip|ipv6) route ",
        r"^(?:ip )?access-list ",
        r"^version \d+\.\d+$",
        r"^(?:enable secret|service (?:timestamps|password-encryption))\b",
        r"^vlan \d+",
        r"^spanning-tree ",
        r"^end$",
    ])
    .expect("valid patterns")
});

/// `true` when the text reads like an IOS config. Takes three different signs
/// and at least one `hostname` or `interface` line: a note that only says
/// `end` and `vlan 10` is not a router.
pub fn detect_cisco_ios(text: &str) -> bool {
    let mut end = text.len().min(SCAN_BYTES);
    while !text.is_char_boundary(end) {
        end -= 1;
    }
    let mut seen = [false; 12];
    let mut bangs = 0;
    for line in text[..end].split('\n') {
        let line = line.strip_suffix('\r').unwrap_or(line);
        if line == "!" {
            bangs += 1;
            continue;
        }
        for index in SIGNS.matches(line) {
            seen[index] = true;
        }
    }
    let anchor = seen[0] || seen[1];
    let signs = seen.iter().filter(|&&s| s).count() + usize::from(bangs >= 2);
    anchor && signs >= 3
}

#[cfg(test)]
mod tests {
    use super::*;

    const CONFIG: &str = "!\nversion 15.2\n!\nhostname sw01\n!\ninterface GigabitEthernet0/1\n description Uplink to core\n switchport mode trunk\n no shutdown\n!\nip route 0.0.0.0 0.0.0.0 192.0.2.1\n!\nend\n";

    #[test]
    fn recognises_a_running_config() {
        assert!(detect_cisco_ios(CONFIG));
        assert!(detect_cisco_ios(&CONFIG.replace('\n', "\r\n")));
    }

    #[test]
    fn needs_more_than_a_stray_keyword() {
        assert!(!detect_cisco_ios("end\nvlan 10\n"));
        assert!(!detect_cisco_ios(
            "Einkaufsliste\n- Milch\n- interface kaufen\n"
        ));
    }

    #[test]
    fn cuts_the_scan_on_a_char_boundary() {
        let long = "ä".repeat(SCAN_BYTES);
        assert!(!detect_cisco_ios(&long));
    }
}
