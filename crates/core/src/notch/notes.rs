pub const MAX_TODOS: usize = 64;
pub const MAX_TODO_CHARS: usize = 120;
pub const MAX_NOTE_CHARS: usize = 1200;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Todo {
    pub text: String,
    pub done: bool,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Workspace {
    todos: Vec<Todo>,
    note: String,
}

impl Workspace {
    pub fn todos(&self) -> &[Todo] {
        &self.todos
    }

    pub fn note(&self) -> &str {
        &self.note
    }

    pub fn pending_count(&self) -> usize {
        self.todos.iter().filter(|t| !t.done).count()
    }

    pub fn done_count(&self) -> usize {
        self.todos.iter().filter(|t| t.done).count()
    }

    pub fn add_todo(&mut self, raw: &str) -> bool {
        let text = clean_single_line(raw, MAX_TODO_CHARS);
        if text.is_empty() {
            return false;
        }
        self.todos.insert(0, Todo { text, done: false });
        self.todos.truncate(MAX_TODOS);
        true
    }

    pub fn toggle_todo(&mut self, index: usize) -> bool {
        let Some(item) = self.todos.get_mut(index) else {
            return false;
        };
        item.done = !item.done;
        true
    }

    pub fn remove_todo(&mut self, index: usize) -> bool {
        if index >= self.todos.len() {
            return false;
        }
        self.todos.remove(index);
        true
    }

    pub fn clear_done(&mut self) -> bool {
        let before = self.todos.len();
        self.todos.retain(|t| !t.done);
        self.todos.len() != before
    }

    pub fn push_note_char(&mut self, ch: char) -> bool {
        let ch = if ch == '\r' { '\n' } else { ch };
        if ch != '\n' && ch.is_control() {
            return false;
        }
        if self.note.chars().count() >= MAX_NOTE_CHARS {
            return false;
        }
        self.note.push(ch);
        true
    }

    pub fn pop_note_char(&mut self) -> bool {
        self.note.pop().is_some()
    }

    pub fn pop_note_word(&mut self) -> bool {
        pop_last_word(&mut self.note)
    }

    pub fn append_note(&mut self, raw: &str) -> bool {
        let normalized = raw.replace("\r\n", "\n").replace('\r', "\n");
        let mut count = self.note.chars().count();
        let mut changed = false;
        for ch in normalized.chars() {
            if ch != '\n' && ch.is_control() {
                continue;
            }
            if count >= MAX_NOTE_CHARS {
                break;
            }
            self.note.push(ch);
            count += 1;
            changed = true;
        }
        changed
    }

    pub fn clear_note(&mut self) -> bool {
        if self.note.is_empty() {
            return false;
        }
        self.note.clear();
        true
    }

    pub fn serialize(&self) -> String {
        let mut out = String::from("# Azr Tasks & Notes\n");
        for item in &self.todos {
            let mark = if item.done { 'x' } else { ' ' };
            out.push_str(&format!("[{mark}] {}\n", item.text));
        }
        out.push_str("---\n");
        out.push_str(&self.note);
        out
    }

    pub fn parse(src: &str) -> Workspace {
        let src = src.strip_prefix('\u{feff}').unwrap_or(src);
        let normalized = src.replace("\r\n", "\n").replace('\r', "\n");
        let mut ws = Workspace::default();
        let mut offset = 0usize;
        let mut note_start = None;

        for line in normalized.split_inclusive('\n') {
            offset += line.len();
            let trimmed = line.strip_suffix('\n').unwrap_or(line);
            if trimmed == "---" {
                note_start = Some(offset);
                break;
            }
            if trimmed.is_empty() || trimmed.starts_with('#') {
                continue;
            }
            let parsed = if let Some(rest) = trimmed.strip_prefix("[ ] ") {
                Some((false, rest))
            } else if let Some(rest) = trimmed
                .strip_prefix("[x] ")
                .or_else(|| trimmed.strip_prefix("[X] "))
            {
                Some((true, rest))
            } else {
                None
            };
            if let Some((done, raw_text)) = parsed {
                if ws.todos.len() < MAX_TODOS {
                    let text = clean_single_line(raw_text, MAX_TODO_CHARS);
                    if !text.is_empty() {
                        ws.todos.push(Todo { text, done });
                    }
                }
            }
        }

        if let Some(start) = note_start {
            ws.append_note(&normalized[start..]);
        }
        ws
    }
}

pub fn pop_last_word(s: &mut String) -> bool {
    if s.is_empty() {
        return false;
    }
    while s.chars().next_back().is_some_and(char::is_whitespace) {
        s.pop();
    }
    while s.chars().next_back().is_some_and(|c| !c.is_whitespace()) {
        s.pop();
    }
    true
}

pub fn clean_single_line(raw: &str, max_chars: usize) -> String {
    let mut out = String::new();
    let mut count = 0usize;
    let mut pending_space = false;
    for ch in raw.chars() {
        if ch.is_control() || ch.is_whitespace() {
            if !out.is_empty() {
                pending_space = true;
            }
            continue;
        }
        if pending_space {
            if count >= max_chars {
                break;
            }
            out.push(' ');
            count += 1;
            pending_space = false;
        }
        if count >= max_chars {
            break;
        }
        out.push(ch);
        count += 1;
    }
    out
}

pub fn wrap_note(text: &str, max_w: f32, measure: impl Fn(&str) -> f32) -> Vec<String> {
    let mut lines = Vec::new();
    for para in text.split('\n') {
        if para.is_empty() {
            lines.push(String::new());
            continue;
        }
        let mut cur = String::new();
        for (i, token) in para.split(' ').enumerate() {
            let cand = if i == 0 {
                token.to_string()
            } else if cur.is_empty() {
                token.to_string()
            } else {
                format!("{cur} {token}")
            };
            if !cand.is_empty() && measure(&cand) <= max_w {
                cur = cand;
                continue;
            }
            if cand.is_empty() {
                continue;
            }
            if !cur.is_empty() {
                lines.push(std::mem::take(&mut cur));
            }
            if measure(token) <= max_w {
                cur = token.to_string();
                continue;
            }
            for ch in token.chars() {
                let mut next = cur.clone();
                next.push(ch);
                if !cur.is_empty() && measure(&next) > max_w {
                    lines.push(std::mem::take(&mut cur));
                }
                cur.push(ch);
            }
        }
        lines.push(cur);
    }
    if lines.is_empty() {
        lines.push(String::new());
    }
    lines
}

pub fn tail_fit(text: &str, max_w: f32, measure: impl Fn(&str) -> f32) -> String {
    if text.is_empty() || measure(text) <= max_w {
        return text.to_string();
    }
    for (idx, _) in text.char_indices().skip(1) {
        let tail = &text[idx..];
        if measure(tail) <= max_w {
            return tail.to_string();
        }
    }
    text.chars()
        .last()
        .map(|c| c.to_string())
        .unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn chars_w(s: &str) -> f32 {
        s.chars().count() as f32
    }

    #[test]
    fn todo_crud_caps_and_counts() {
        let mut ws = Workspace::default();
        assert!(!ws.add_todo("   \n\t "));
        assert!(ws.add_todo("  Buy\tmilk\nand  coffee  "));
        assert!(ws.add_todo("Ship Azr stage 1"));
        assert_eq!(ws.todos().len(), 2);
        assert_eq!(ws.todos()[0].text, "Ship Azr stage 1");
        assert_eq!(ws.todos()[1].text, "Buy milk and coffee");
        assert_eq!((ws.pending_count(), ws.done_count()), (2, 0));

        assert!(ws.toggle_todo(0));
        assert!(!ws.toggle_todo(99));
        assert_eq!((ws.pending_count(), ws.done_count()), (1, 1));

        assert!(ws.clear_done());
        assert!(!ws.clear_done());
        assert_eq!(ws.todos().len(), 1);
        assert_eq!(ws.todos()[0].text, "Buy milk and coffee");

        assert!(ws.remove_todo(0));
        assert!(!ws.remove_todo(0));

        for i in 0..(MAX_TODOS + 10) {
            assert!(ws.add_todo(&format!("Task {i}")));
        }
        assert_eq!(ws.todos().len(), MAX_TODOS);
        assert_eq!(ws.todos()[0].text, format!("Task {}", MAX_TODOS + 9));

        let long = "x".repeat(MAX_TODO_CHARS + 50);
        assert!(ws.add_todo(&long));
        assert_eq!(ws.todos()[0].text.chars().count(), MAX_TODO_CHARS);
    }

    #[test]
    fn notes_editing_and_round_trip_with_separators_and_unicode() {
        let mut ws = Workspace::default();
        assert!(!ws.clear_note());
        assert!(ws.add_todo("Kerjain fitur Azr"));
        assert!(ws.add_todo("Cek build Windows"));
        assert!(ws.toggle_todo(1));
        assert!(ws.append_note("Catatan kerja:\r\n---\r\n1. Selesai OSD 🚀\n"));
        assert!(ws.push_note_char('2'));
        assert!(!ws.push_note_char('\x07'));

        let saved = ws.serialize();
        let loaded = Workspace::parse(&format!("\u{feff}{}", saved.replace('\n', "\r\n")));
        assert_eq!(loaded, ws);

        let empty_loaded = Workspace::parse(&Workspace::default().serialize());
        assert_eq!(empty_loaded, Workspace::default());

        let mut capped = Workspace::default();
        let big = "a".repeat(MAX_NOTE_CHARS + 200);
        assert!(capped.append_note(&big));
        assert_eq!(capped.note().chars().count(), MAX_NOTE_CHARS);
        assert!(!capped.push_note_char('b'));
    }

    #[test]
    fn wrap_note_tail_fit_and_pop_last_word() {
        assert_eq!(wrap_note("", 10.0, chars_w), vec![""]);
        assert_eq!(wrap_note("hello ", 10.0, chars_w), vec!["hello "]);
        assert_eq!(
            wrap_note("one two three", 7.0, chars_w),
            vec!["one two", "three"]
        );
        assert_eq!(wrap_note("a\nb\n", 10.0, chars_w), vec!["a", "b", ""]);
        assert_eq!(
            wrap_note("hi abcdefghij", 4.0, chars_w),
            vec!["hi", "abcd", "efgh", "ij"]
        );

        assert_eq!(tail_fit("short", 10.0, chars_w), "short");
        assert_eq!(tail_fit("abcdefghij", 4.0, chars_w), "ghij");

        let mut s = String::from("hello world  ");
        assert!(pop_last_word(&mut s));
        assert_eq!(s, "hello ");
        assert!(pop_last_word(&mut s));
        assert_eq!(s, "");
        assert!(!pop_last_word(&mut s));
    }
}
