#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Verdict {
    Wake,
    Exit,
    Ignore,
    Incomplete,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Focus {
    In,
    Out,
}

enum Scan {
    Done(usize),
    Incomplete,
}

pub(crate) fn focus_change(input: &[u8]) -> Option<Focus> {
    let mut index = 0;
    let mut focus = None;
    while index < input.len() {
        if input[index] != 0x1b {
            index += 1;
            continue;
        }
        match scan_escape(input, index) {
            Scan::Done(next) => {
                let token = &input[index..next];
                if token == b"\x1b[I" {
                    focus = Some(Focus::In);
                } else if token == b"\x1b[O" {
                    focus = Some(Focus::Out);
                }
                index = next;
            }
            Scan::Incomplete => break,
        }
    }
    focus
}

pub(crate) fn classify(input: &[u8], settled: bool) -> Verdict {
    if input.contains(&0x03) {
        return Verdict::Exit;
    }
    let mut index = 0;
    while index < input.len() {
        let byte = input[index];
        if byte == 0x1b {
            match scan_escape(input, index) {
                Scan::Done(next) => {
                    index = next;
                    continue;
                }
                Scan::Incomplete => {
                    if !settled {
                        return Verdict::Incomplete;
                    }
                    return if index + 1 == input.len() {
                        Verdict::Wake
                    } else {
                        Verdict::Ignore
                    };
                }
            }
        }
        match byte {
            b'\r' | b'\n' | 0x20..=0x7e | 0xc2..=0xf4 => return Verdict::Wake,
            _ => index += 1,
        }
    }
    Verdict::Ignore
}

fn scan_escape(input: &[u8], start: usize) -> Scan {
    let Some(&kind) = input.get(start + 1) else {
        return Scan::Incomplete;
    };
    match kind {
        b'[' => scan_csi(input, start),
        b'O' => {
            if input.len() > start + 2 {
                Scan::Done(start + 3)
            } else {
                Scan::Incomplete
            }
        }
        b']' => scan_string(input, start + 2, true),
        b'P' | b'X' | b'^' | b'_' => scan_string(input, start + 2, false),
        _ => Scan::Done(start + 2),
    }
}

fn scan_csi(input: &[u8], start: usize) -> Scan {
    let mut index = start + 2;
    if input.get(index) == Some(&b'M') {
        index += 1;
        return if input.len() >= index + 3 {
            Scan::Done(index + 3)
        } else {
            Scan::Incomplete
        };
    }
    while index < input.len() {
        let byte = input[index];
        if (0x40..=0x7e).contains(&byte) {
            return Scan::Done(index + 1);
        }
        if !(0x20..=0x3f).contains(&byte) {
            return Scan::Done(index);
        }
        index += 1;
    }
    Scan::Incomplete
}

fn scan_string(input: &[u8], mut index: usize, bel: bool) -> Scan {
    while index < input.len() {
        match input[index] {
            0x07 if bel => return Scan::Done(index + 1),
            0x1b => {
                let Some(&next) = input.get(index + 1) else {
                    return Scan::Incomplete;
                };
                if next == b'\\' {
                    return Scan::Done(index + 2);
                }
                index += 1;
            }
            _ => index += 1,
        }
    }
    Scan::Incomplete
}

#[cfg(test)]
#[path = "wake_key_tests.rs"]
mod tests;
