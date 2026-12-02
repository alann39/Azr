use std::collections::HashSet;

pub const MAX_NOTIFS: usize = 32;
pub const DEFAULT_BANNER_HIDE_S: u8 = 5;
pub const BANNER_RESUME_MIN_MS: i64 = 1500;

#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
enum BannerPhase {
    #[default]
    Hidden,
    Pending,
    Showing {
        started_at: i64,
        remaining_ms: i64,
        paused: bool,
    },
    Sticky,
}

/// Lifecycle state for the compact notification banner auto-hide timer.
#[derive(Clone, Copy, Debug, Default)]
pub struct BannerTimer {
    phase: BannerPhase,
}

impl BannerTimer {
    pub fn wants_banner(&self) -> bool {
        !matches!(self.phase, BannerPhase::Hidden)
    }

    pub fn clear(&mut self) {
        self.phase = BannerPhase::Hidden;
    }

    pub fn trigger(&mut self, duration_ms: i64) {
        self.phase = if duration_ms <= 0 {
            BannerPhase::Sticky
        } else {
            BannerPhase::Pending
        };
    }

    pub fn set_duration(&mut self, duration_ms: i64, now_ms: i64) {
        match self.phase {
            BannerPhase::Hidden => {}
            BannerPhase::Pending => {
                if duration_ms <= 0 {
                    self.phase = BannerPhase::Sticky;
                }
            }
            BannerPhase::Sticky => {
                if duration_ms > 0 {
                    self.phase = BannerPhase::Pending;
                }
            }
            BannerPhase::Showing {
                started_at,
                remaining_ms,
                paused,
            } => {
                if duration_ms <= 0 {
                    self.phase = BannerPhase::Sticky;
                    return;
                }
                let rem = if paused {
                    remaining_ms
                } else {
                    (remaining_ms - now_ms.saturating_sub(started_at)).max(0)
                };
                let next = rem.min(duration_ms);
                self.phase = if next == 0 {
                    BannerPhase::Hidden
                } else {
                    BannerPhase::Showing {
                        started_at: now_ms,
                        remaining_ms: next,
                        paused,
                    }
                };
            }
        }
    }

    pub fn sync_display(
        &mut self,
        visible_on_screen: bool,
        hovered: bool,
        duration_ms: i64,
        now_ms: i64,
    ) -> Option<i64> {
        loop {
            match self.phase {
                BannerPhase::Hidden => return None,
                BannerPhase::Sticky => {
                    if duration_ms > 0 {
                        self.phase = BannerPhase::Pending;
                        continue;
                    }
                    return None;
                }
                BannerPhase::Pending => {
                    if !visible_on_screen {
                        return None;
                    }
                    if duration_ms <= 0 {
                        self.phase = BannerPhase::Sticky;
                        return None;
                    }
                    self.phase = BannerPhase::Showing {
                        started_at: now_ms,
                        remaining_ms: duration_ms,
                        paused: hovered,
                    };
                    return (!hovered).then_some(duration_ms);
                }
                BannerPhase::Showing {
                    started_at,
                    remaining_ms,
                    paused,
                } => {
                    if duration_ms <= 0 {
                        self.phase = BannerPhase::Sticky;
                        return None;
                    }
                    if !visible_on_screen {
                        let rem = if paused {
                            remaining_ms
                        } else {
                            (remaining_ms - now_ms.saturating_sub(started_at)).max(0)
                        };
                        self.phase = if rem == 0 {
                            BannerPhase::Hidden
                        } else {
                            BannerPhase::Showing {
                                started_at: now_ms,
                                remaining_ms: rem,
                                paused: true,
                            }
                        };
                        return None;
                    }
                    if hovered {
                        let rem = if paused {
                            remaining_ms
                        } else {
                            (remaining_ms - now_ms.saturating_sub(started_at)).max(0)
                        };
                        self.phase = BannerPhase::Showing {
                            started_at: now_ms,
                            remaining_ms: rem,
                            paused: true,
                        };
                        return None;
                    }
                    if paused {
                        let grace = BANNER_RESUME_MIN_MS.min(duration_ms);
                        let rem = remaining_ms.max(grace).min(duration_ms);
                        self.phase = BannerPhase::Showing {
                            started_at: now_ms,
                            remaining_ms: rem,
                            paused: false,
                        };
                        return Some(rem);
                    }
                    let rem = (remaining_ms - now_ms.saturating_sub(started_at)).max(0);
                    if rem == 0 {
                        self.phase = BannerPhase::Hidden;
                        return None;
                    }
                    return Some(rem);
                }
            }
        }
    }

    pub fn tick(&mut self, now_ms: i64) -> bool {
        if let BannerPhase::Showing {
            started_at,
            remaining_ms,
            paused: false,
        } = self.phase
        {
            if now_ms.saturating_sub(started_at) >= remaining_ms {
                self.phase = BannerPhase::Hidden;
                return true;
            }
        }
        false
    }
}

const WINDOWS_TO_UNIX_EPOCH_100NS: i64 = 116_444_736_000_000_000;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Notif {
    pub id: i64,
    pub app_id: String,
    pub app_name: String,
    pub title: String,
    pub body: String,
    pub time_label: String,
    pub arrival_ms: i64,
    pub unread: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct IngestResult {
    pub changed: bool,
    pub new_unread: usize,
}

pub fn filetime_to_unix_ms(ft: i64) -> i64 {
    if ft <= WINDOWS_TO_UNIX_EPOCH_100NS {
        0
    } else {
        (ft - WINDOWS_TO_UNIX_EPOCH_100NS) / 10_000
    }
}

pub fn decode_xml_entities(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(amp) = rest.find('&') {
        out.push_str(&rest[..amp]);
        let after = &rest[amp + 1..];
        let Some(semi) = after.find(';').filter(|&i| i <= 12) else {
            out.push('&');
            rest = after;
            continue;
        };
        let entity = &after[..semi];
        let decoded = match entity {
            "amp" => Some('&'),
            "lt" => Some('<'),
            "gt" => Some('>'),
            "quot" => Some('"'),
            "apos" => Some('\''),
            _ if entity.starts_with("#x") || entity.starts_with("#X") => {
                u32::from_str_radix(&entity[2..], 16)
                    .ok()
                    .and_then(char::from_u32)
            }
            _ if entity.starts_with('#') => {
                entity[1..].parse::<u32>().ok().and_then(char::from_u32)
            }
            _ => None,
        };
        if let Some(ch) = decoded {
            out.push(ch);
            rest = &after[semi + 1..];
        } else {
            out.push('&');
            rest = after;
        }
    }
    out.push_str(rest);
    out
}

fn normalize_ws(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for word in s.split_whitespace() {
        if !out.is_empty() {
            out.push(' ');
        }
        out.push_str(word);
    }
    out
}

fn decode_cdata_segments(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut rest = s;
    while let Some(start) = rest.find("<![CDATA[") {
        out.push_str(&decode_xml_entities(&rest[..start]));
        let cdata_start = start + "<![CDATA[".len();
        let tail = &rest[cdata_start..];
        if let Some(end) = tail.find("]]>") {
            out.push_str(&tail[..end]);
            rest = &tail[end + 3..];
        } else {
            out.push_str(tail);
            return out;
        }
    }
    out.push_str(&decode_xml_entities(rest));
    out
}

fn strip_inline_tags(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    let mut i = 0;
    let bytes = s.as_bytes();
    while i < bytes.len() {
        if s[i..].starts_with("<![CDATA[") {
            let tail = &s[i + "<![CDATA[".len()..];
            if let Some(end) = tail.find("]]>") {
                out.push_str(&s[i..i + "<![CDATA[".len() + end + 3]);
                i += "<![CDATA[".len() + end + 3;
                continue;
            }
        }
        if bytes[i] == b'<' {
            if let Some(close) = s[i..].find('>') {
                i += close + 1;
                continue;
            }
        }
        let ch = s[i..].chars().next().unwrap();
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

fn find_closing_quote_gt(bytes: &[u8], mut i: usize) -> Option<usize> {
    let mut quote: Option<u8> = None;
    while i < bytes.len() {
        let b = bytes[i];
        match quote {
            Some(q) if b == q => quote = None,
            None if b == b'"' || b == b'\'' => quote = Some(b),
            None if b == b'>' => return Some(i),
            _ => {}
        }
        i += 1;
    }
    None
}

fn find_ascii_ci(haystack: &str, needle: &[u8], from: usize) -> Option<usize> {
    let bytes = haystack.as_bytes();
    if needle.is_empty() || from + needle.len() > bytes.len() {
        return None;
    }
    (from..=bytes.len() - needle.len())
        .find(|&pos| bytes[pos..pos + needle.len()].eq_ignore_ascii_case(needle))
}

fn is_attribution_attrs(attrs: &str) -> bool {
    let compact: String = attrs
        .chars()
        .filter(|c| !c.is_ascii_whitespace())
        .map(|c| c.to_ascii_lowercase())
        .collect();
    compact.contains("placement=\"attribution\"") || compact.contains("placement='attribution'")
}

pub fn parse_toast_xml(raw: &str) -> (String, String) {
    let trimmed = raw.trim_start_matches('\u{FEFF}').trim_end_matches('\0');
    let bytes = trimmed.as_bytes();
    let mut texts: Vec<String> = Vec::new();
    let mut i = 0;

    while let Some(open) = find_ascii_ci(trimmed, b"<text", i) {
        let after_tag = open + 5;
        let Some(&next_b) = bytes.get(after_tag) else {
            break;
        };
        if !matches!(next_b, b'>' | b'/' | b' ' | b'\t' | b'\r' | b'\n') {
            i = after_tag;
            continue;
        }
        let Some(gt) = find_closing_quote_gt(bytes, after_tag) else {
            break;
        };
        let attrs = &trimmed[after_tag..gt];
        if attrs.trim_end().ends_with('/') {
            i = gt + 1;
            continue;
        }
        let content_start = gt + 1;
        let Some(close) = find_ascii_ci(trimmed, b"</text>", content_start) else {
            break;
        };
        let inner = &trimmed[content_start..close];
        i = close + 7;

        if is_attribution_attrs(attrs) {
            continue;
        }
        let clean = normalize_ws(&decode_cdata_segments(&strip_inline_tags(inner)));
        if !clean.is_empty() {
            texts.push(clean);
        }
    }

    if texts.is_empty() {
        return (String::new(), String::new());
    }
    let title = texts.remove(0);
    let body = texts.join(" \u{00B7} ");
    (title, body)
}

pub fn friendly_app_name(primary_id: &str) -> String {
    let raw = primary_id.trim();
    if raw.is_empty() {
        return "Notification".to_string();
    }
    let lower = raw.to_ascii_lowercase();
    for (needle, name) in [
        ("whatsapp", "WhatsApp"),
        ("discord", "Discord"),
        ("telegram", "Telegram"),
        ("slack", "Slack"),
        ("chrome", "Chrome"),
        ("msedge", "Edge"),
        ("firefox", "Firefox"),
        ("brave", "Brave"),
        ("spotify", "Spotify"),
        ("msteams", "Teams"),
        ("teams", "Teams"),
        ("outlook", "Outlook"),
        ("windowscommunicationsapps", "Mail"),
        ("visualstudiocode", "VS Code"),
        ("vscode", "VS Code"),
        ("sechealthui", "Windows Security"),
        ("windows.systemtoast", "Windows"),
        ("steam", "Steam"),
        ("explorer", "Explorer"),
        ("naver.line", "LINE"),
        ("linecorp", "LINE"),
    ] {
        if lower.contains(needle) {
            return name.to_string();
        }
    }

    let file = raw.rsplit(['\\', '/']).next().unwrap_or(raw);
    let before_bang = file.split('!').next().unwrap_or(file);
    let no_exe = if before_bang.to_ascii_lowercase().ends_with(".exe") {
        &before_bang[..before_bang.len() - 4]
    } else {
        before_bang
    };
    let no_family = match no_exe.rsplit_once('_') {
        Some((head, hash))
            if (8..=16).contains(&hash.len())
                && hash.bytes().all(|b| b.is_ascii_alphanumeric()) =>
        {
            head
        }
        _ => no_exe,
    };

    let candidate = no_family
        .split('.')
        .rev()
        .find(|seg| {
            let s = seg.trim();
            !s.is_empty()
                && !matches!(
                    s.to_ascii_lowercase().as_str(),
                    "app" | "desktop" | "client" | "exe" | "main" | "win32" | "toast" | "com"
                )
        })
        .unwrap_or(no_family)
        .replace(['_', '-'], " ");
    let candidate = normalize_ws(&candidate);
    if candidate.is_empty() {
        return "Notification".to_string();
    }
    let mut chars = candidate.chars();
    let Some(first) = chars.next() else {
        return "Notification".to_string();
    };
    let mut titled = String::with_capacity(candidate.len());
    for c in first.to_uppercase() {
        titled.push(c);
    }
    titled.push_str(chars.as_str());
    titled
}

#[derive(Default)]
pub struct Inbox {
    items: Vec<Notif>,
    seen: HashSet<i64>,
    dismissed: HashSet<i64>,
    bootstrapped: bool,
}

impl Inbox {
    pub fn ingest(&mut self, incoming: Vec<Notif>) -> IngestResult {
        if !self.bootstrapped {
            self.bootstrapped = true;
            for mut n in incoming {
                self.seen.insert(n.id);
                if self.dismissed.contains(&n.id) || self.items.iter().any(|x| x.id == n.id) {
                    continue;
                }
                n.unread = false;
                self.items.push(n);
            }
            self.sort_and_trim();
            return IngestResult {
                changed: !self.items.is_empty(),
                new_unread: 0,
            };
        }

        let mut new_unread = 0;
        for mut n in incoming {
            if !self.seen.insert(n.id) || self.dismissed.contains(&n.id) {
                continue;
            }
            n.unread = true;
            self.items.push(n);
            new_unread += 1;
        }
        if new_unread > 0 {
            self.sort_and_trim();
        }
        IngestResult {
            changed: new_unread > 0,
            new_unread,
        }
    }

    pub fn push_live(&mut self, mut n: Notif) -> bool {
        self.dismissed.remove(&n.id);
        self.items.retain(|x| x.id != n.id);
        self.seen.insert(n.id);
        n.unread = true;
        self.items.insert(0, n);
        self.items.truncate(MAX_NOTIFS);
        true
    }

    fn sort_and_trim(&mut self) {
        self.items.sort_by(|a, b| {
            b.arrival_ms
                .cmp(&a.arrival_ms)
                .then_with(|| b.id.cmp(&a.id))
        });
        self.items.truncate(MAX_NOTIFS);
    }

    pub fn items(&self) -> &[Notif] {
        &self.items
    }

    pub fn unread_count(&self) -> usize {
        self.items.iter().filter(|n| n.unread).count()
    }

    pub fn latest_unread(&self) -> Option<&Notif> {
        self.items.iter().find(|n| n.unread)
    }

    pub fn mark_all_read(&mut self) -> bool {
        let mut changed = false;
        for n in &mut self.items {
            if n.unread {
                n.unread = false;
                changed = true;
            }
        }
        changed
    }

    pub fn dismiss_index(&mut self, idx: usize) -> bool {
        if idx >= self.items.len() {
            return false;
        }
        let removed = self.items.remove(idx);
        self.dismissed.insert(removed.id);
        true
    }

    pub fn dismiss_latest_unread(&mut self) -> bool {
        let Some(idx) = self.items.iter().position(|n| n.unread) else {
            return false;
        };
        self.dismiss_index(idx)
    }

    pub fn clear_all(&mut self) -> bool {
        if self.items.is_empty() {
            return false;
        }
        for n in self.items.drain(..) {
            self.dismissed.insert(n.id);
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk(id: i64, arrival_ms: i64, app: &str, title: &str) -> Notif {
        Notif {
            id,
            app_id: app.to_string(),
            app_name: friendly_app_name(app),
            title: title.to_string(),
            body: "Preview body".to_string(),
            time_label: "09:41".to_string(),
            arrival_ms,
            unread: false,
        }
    }

    #[test]
    fn parses_windows_toast_xml_entities_and_attribution() {
        let xml = "\u{FEFF}<toast><visual><binding template=\"ToastGeneric\"><text>Raka &amp; Tim</text><text>Deploy v2 &lt;ready&gt;\n  check logs &#x2713;</text><text placement=\"attribution\">WhatsApp</text><text><![CDATA[Raw & kept <tag>]]></text></binding></visual></toast>\0";
        let (title, body) = parse_toast_xml(xml);
        assert_eq!(title, "Raka & Tim");
        assert_eq!(body, "Deploy v2 <ready> check logs ✓ · Raw & kept <tag>");
    }

    #[test]
    fn handles_self_closing_and_case_insensitive_text_tags() {
        let xml = "<toast><visual><binding><TEXT id=\"1\"/><Text>Ping</Text><text placement = 'attribution'>Via</text><text>Body line</text></binding></visual></toast>";
        assert_eq!(
            parse_toast_xml(xml),
            ("Ping".to_string(), "Body line".to_string())
        );
    }

    #[test]
    fn maps_friendly_app_names_for_aumids_and_paths() {
        assert_eq!(
            friendly_app_name("5319275A.WhatsAppDesktop_cv1g1gvanyjgm!App"),
            "WhatsApp"
        );
        assert_eq!(friendly_app_name("com.squirrel.Discord.Discord"), "Discord");
        assert_eq!(friendly_app_name("MSEdge"), "Edge");
        assert_eq!(
            friendly_app_name(r"C:\Program Files\Figma\Figma.exe"),
            "Figma"
        );
        assert_eq!(
            friendly_app_name("Vendor.AwesomeTool_8wekyb3d8bbwe!App"),
            "AwesomeTool"
        );
        assert_eq!(friendly_app_name(""), "Notification");
    }

    #[test]
    fn converts_windows_filetime_to_unix_ms() {
        assert_eq!(filetime_to_unix_ms(0), 0);
        assert_eq!(filetime_to_unix_ms(WINDOWS_TO_UNIX_EPOCH_100NS), 0);
        assert_eq!(
            filetime_to_unix_ms(WINDOWS_TO_UNIX_EPOCH_100NS + 1_500_000_000),
            150_000
        );
    }

    #[test]
    fn inbox_stays_quiet_on_boot_then_alerts_until_dismissed() {
        let mut inbox = Inbox::default();
        let boot = inbox.ingest(vec![
            mk(1, 1000, "Chrome", "Old 1"),
            mk(2, 2000, "Slack", "Old 2"),
        ]);
        assert!(boot.changed);
        assert_eq!(boot.new_unread, 0);
        assert_eq!(inbox.unread_count(), 0);
        assert_eq!(inbox.items().len(), 2);
        assert_eq!(inbox.items()[0].id, 2);

        let arrival = inbox.ingest(vec![
            mk(2, 2000, "Slack", "Old 2"),
            mk(3, 3000, "Discord", "New message"),
        ]);
        assert_eq!(
            arrival,
            IngestResult {
                changed: true,
                new_unread: 1
            }
        );
        assert_eq!(inbox.unread_count(), 1);
        assert_eq!(inbox.latest_unread().unwrap().id, 3);

        assert!(inbox.dismiss_latest_unread());
        assert_eq!(inbox.unread_count(), 0);
        // Re-polling the same DB row must never resurrect a dismissed item.
        let repoll = inbox.ingest(vec![mk(3, 3000, "Discord", "New message")]);
        assert!(!repoll.changed);
        assert_eq!(inbox.items().len(), 2);

        let arrival2 = inbox.ingest(vec![mk(4, 4000, "Telegram", "Ping")]);
        assert_eq!(arrival2.new_unread, 1);
        assert!(inbox.mark_all_read());
        assert_eq!(inbox.unread_count(), 0);
        assert_eq!(inbox.items().len(), 3);

        assert!(inbox.clear_all());
        assert!(inbox.items().is_empty());
    }

    #[test]
    fn banner_timer_auto_hides_without_clearing_inbox_unread() {
        let mut inbox = Inbox::default();
        assert!(inbox.ingest(vec![mk(1, 1000, "WhatsApp", "Hi")]).new_unread == 0);
        assert_eq!(
            inbox
                .ingest(vec![mk(2, 2000, "WhatsApp", "Ping")])
                .new_unread,
            1
        );

        let mut bt = BannerTimer::default();
        assert!(!bt.wants_banner());
        bt.trigger(5000);
        assert!(bt.wants_banner());
        assert_eq!(bt.sync_display(true, false, 5000, 100), Some(5000));
        assert!(!bt.tick(5099));
        assert!(bt.wants_banner());
        assert!(bt.tick(5100));
        assert!(!bt.wants_banner());
        assert_eq!(inbox.unread_count(), 1);
    }

    #[test]
    fn banner_timer_pauses_on_hover_and_applies_leave_grace() {
        let mut bt = BannerTimer::default();
        bt.trigger(5000);
        assert_eq!(bt.sync_display(true, false, 5000, 0), Some(5000));
        assert_eq!(bt.sync_display(true, true, 5000, 4500), None);
        assert!(!bt.tick(60_000));
        assert!(bt.wants_banner());

        assert_eq!(bt.sync_display(true, false, 5000, 60_000), Some(1500));
        assert!(!bt.tick(61_499));
        assert!(bt.tick(61_500));
        assert!(!bt.wants_banner());
    }

    #[test]
    fn banner_timer_defers_while_hidden_or_fullscreen_and_resets_on_burst() {
        let mut bt = BannerTimer::default();
        bt.trigger(5000);
        assert_eq!(bt.sync_display(false, false, 5000, 0), None);
        assert!(!bt.tick(30_000));
        assert!(bt.wants_banner());

        // Returning to desktop starts the full duration.
        assert_eq!(bt.sync_display(true, false, 5000, 30_000), Some(5000));
        // Burst arrival at 33_000ms resets back to full 5000ms.
        bt.trigger(5000);
        assert_eq!(bt.sync_display(true, false, 5000, 33_000), Some(5000));
        assert!(!bt.tick(37_999));
        assert!(bt.tick(38_000));

        // Interrupting mid-countdown preserves remaining time across fullscreen.
        bt.trigger(5000);
        assert_eq!(bt.sync_display(true, false, 5000, 40_000), Some(5000));
        assert_eq!(bt.sync_display(false, false, 5000, 42_000), None);
        assert_eq!(bt.sync_display(true, false, 5000, 50_000), Some(3000));
        assert!(bt.tick(53_000));
    }

    #[test]
    fn banner_timer_supports_sticky_off_mode_and_clear() {
        let mut bt = BannerTimer::default();
        bt.trigger(0);
        assert!(bt.wants_banner());
        assert_eq!(bt.sync_display(true, false, 0, 0), None);
        assert!(!bt.tick(999_999));
        assert!(bt.wants_banner());

        bt.set_duration(3000, 10_000);
        assert_eq!(bt.sync_display(true, false, 3000, 10_000), Some(3000));
        bt.set_duration(0, 11_000);
        assert_eq!(bt.sync_display(true, false, 0, 11_000), None);
        assert!(bt.wants_banner());

        bt.clear();
        assert!(!bt.wants_banner());
    }
}
