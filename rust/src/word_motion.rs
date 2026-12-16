// Word motions as fish's line editor makes them (src/word-motion.ts, from
// fish src/reader/word_motion.rs), for the REPL: Option+Left/Right move by
// word, Ctrl+W kills back to the start of a path component, Option+Backspace
// and Option+D kill a word. Text is characters.

#[derive(Clone, Copy, PartialEq)]
pub enum Style {
    Punctuation,
    PathComponents,
    Whitespace,
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Class {
    Blank,
    Newline,
    Punctuation,
    Word,
    Emoji,
    Kana,
    Cjk,
    Hangul,
}

fn within(c: u32, ranges: &[(u32, u32)]) -> bool {
    ranges.iter().any(|(a, b)| (*a..=*b).contains(&c))
}

// vim's character classes, which fish uses: _ is punctuation, not a word
// character. (Scripts by their blocks: the standard library has no tables.)
fn class_of(c: char) -> Class {
    let code = c as u32;
    if code < 0x100 {
        if c == '\n' {
            return Class::Newline;
        }
        if matches!(c, ' ' | '\t' | '\0' | '\u{a0}') {
            return Class::Blank;
        }
        return if c.is_ascii_alphanumeric() || code >= 0xc0 && c != '×' && c != '÷' { Class::Word } else { Class::Punctuation };
    }
    if within(code, &[(0x1f000, 0x1faff), (0x2600, 0x27bf), (0x1f900, 0x1f9ff), (0x2b00, 0x2bff)]) {
        return Class::Emoji;
    }
    if c.is_whitespace() {
        return Class::Blank;
    }
    if within(code, &[(0x3040, 0x30ff), (0x31f0, 0x31ff), (0xff66, 0xff9f)]) {
        return Class::Kana;
    }
    if within(code, &[(0x3400, 0x4dbf), (0x4e00, 0x9fff), (0xf900, 0xfaff), (0x20000, 0x2ffff)]) {
        return Class::Cjk;
    }
    if within(code, &[(0x1100, 0x11ff), (0x3130, 0x318f), (0xac00, 0xd7af)]) {
        return Class::Hangul;
    }
    // (Punctuation and symbols: their general blocks.)
    if within(code, &[(0x2000, 0x206f), (0x20a0, 0x20cf), (0x2100, 0x23ff), (0x2500, 0x25ff), (0x2e00, 0x2e7f), (0x3000, 0x303f), (0xfe30, 0xfe4f), (0xff00, 0xff0f), (0xff1a, 0xff20), (0xff3b, 0xff40), (0xff5b, 0xff65)]) {
        return Class::Punctuation;
    }
    Class::Word
}
fn bigword_class(c: char) -> Class {
    match class_of(c) {
        Class::Newline => Class::Newline,
        Class::Blank => Class::Blank,
        _ => Class::Word,
    }
}
fn is_blank(c: char) -> bool {
    class_of(c) == Class::Blank
}

// A state machine consuming characters in its direction until it stops.
enum Machine {
    Word { backward: bool, bigword: bool, last: Option<Class> },
    PathBackward(u8),
    PathForward(u8),
}

#[derive(PartialEq)]
enum Transition {
    Blank,
    Component,
    Punctuation,
    Skip,
}

// / = { , } ' " : @ # and what ends a shell token separate path components.
fn is_path_component_char(c: char) -> bool {
    !" \n\t\r\0|;<>/={,}'\":@#".contains(c)
}
fn backslashed(text: &[char], at: usize) -> bool {
    let mut n = 0;
    while at >= n + 1 && text[at - n - 1] == '\\' {
        n += 1;
    }
    n % 2 == 1
}
fn path_transition(text: &[char], at: usize) -> Transition {
    let (c, escaped) = (text[at], backslashed(text, at));
    if c == '\\' && !escaped {
        return Transition::Skip;
    }
    if is_blank(c) && !escaped {
        Transition::Blank
    } else if escaped || is_path_component_char(c) {
        Transition::Component
    } else {
        Transition::Punctuation
    }
}

impl Machine {
    fn new(style: Style, backward: bool) -> Machine {
        match style {
            Style::PathComponents if backward => Machine::PathBackward(0),
            Style::PathComponents => Machine::PathForward(0),
            _ => Machine::Word { backward, bigword: style == Style::Whitespace, last: None },
        }
    }
    fn consume(&mut self, text: &[char], at: usize) -> bool {
        match self {
            Machine::Word { backward, bigword, last } => {
                let now = if *bigword { bigword_class(text[at]) } else { class_of(text[at]) };
                if let Some(l) = *last {
                    use Class::*;
                    let stop = if *backward {
                        match l {
                            Blank => false,
                            Newline => now == Newline,
                            _ => now == Blank || now == Newline || now != l,
                        }
                    } else {
                        match l {
                            Blank => now != Blank && now != Newline,
                            Newline => now != Blank,
                            _ => now != Blank && now != Newline && now != l,
                        }
                    };
                    if stop {
                        return false;
                    }
                }
                *last = Some(now);
                true
            }
            // (States: 0 initial, 1 punctuation, 2 component, 3 space, 4 end
            // of a component, 5 end of punctuation.)
            Machine::PathBackward(state) => {
                let t = path_transition(text, at);
                if t == Transition::Skip {
                    return true;
                }
                let next = match (*state, t) {
                    (0, Transition::Blank) => Some(3),
                    (0, Transition::Component) => Some(2),
                    (0, Transition::Punctuation) => Some(1),
                    (1, Transition::Component) => Some(4),
                    (1, Transition::Punctuation) => Some(1),
                    (2, Transition::Component) => Some(4),
                    (3, Transition::Blank) => Some(3),
                    (3, Transition::Component) => Some(2),
                    (3, Transition::Punctuation) => Some(5),
                    (4, Transition::Component) => Some(4),
                    (5, Transition::Punctuation) => Some(5),
                    _ => None,
                };
                match next {
                    Some(s) => {
                        *state = s;
                        true
                    }
                    None => false,
                }
            }
            // (States: 0 initial, 1 component, 2 punctuation, 3 blank.)
            Machine::PathForward(state) => {
                let t = path_transition(text, at);
                if t == Transition::Skip {
                    return true;
                }
                if *state == 2 && t == Transition::Component || *state == 3 && t != Transition::Blank {
                    return false;
                }
                *state = match t {
                    Transition::Component => 1,
                    Transition::Punctuation => 2,
                    _ => 3,
                };
                true
            }
        }
    }
}

// Where moving a word from pos ends (fish's move_word): to_word_end runs the
// opposite direction's machine, stopping at a word's last character.
pub fn move_word(text: &[char], pos: usize, right: bool, style: Style, to_word_end: bool) -> usize {
    let len = text.len() as isize;
    let mut pos = pos as isize;
    let end = if right { if to_word_end { len - 1 } else { len } } else if to_word_end { -1 } else { 0 };
    if pos == if right { len } else { 0 } {
        return pos as usize;
    }
    let mut machine = Machine::new(style, if to_word_end { right } else { !right });
    while pos != end {
        if pos == len && (right || to_word_end) {
            if !right && to_word_end && pos != 0 {
                pos -= 1;
            } else {
                break;
            }
        }
        let at = if right { if to_word_end { pos + 1 } else { pos } } else if to_word_end { pos } else { pos - 1 };
        if at < 0 || at >= len || !machine.consume(text, at as usize) {
            break;
        }
        pos += if right { 1 } else { -1 };
    }
    pos.max(0) as usize
}

// Emacs forward-word (Option+Right, Option+D): to just past the end of the
// word, or one character on when already at a word's end.
pub fn forward_word_end(text: &[char], pos: usize, style: Style) -> usize {
    let classify = |c: char| if style == Style::Punctuation { class_of(c) } else { bigword_class(c) };
    if pos + 1 < text.len() {
        let now = classify(text[pos]);
        if now != Class::Blank && now != Class::Newline && classify(text[pos + 1]) != now {
            return pos + 1;
        }
    }
    let at = move_word(text, pos, true, style, true);
    if at < text.len() {
        at + 1
    } else {
        at
    }
}
