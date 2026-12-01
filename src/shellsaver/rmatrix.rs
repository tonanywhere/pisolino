use super::{Embedded, Shellsaver};
use rustix::{
    event::{self, PollFlags},
    termios::{tcgetwinsize, Winsize},
};
use signal_hook::consts::SIGWINCH;
use std::{
    io::{self, Write},
    os::fd::AsFd,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
    time::{Duration, SystemTime, UNIX_EPOCH},
};

const GREEN: &[u8] = b"\x1b[32m";
const WHITE: &[u8] = b"\x1b[37m";
const RESET: &[u8] = b"\x1b[0m";
const ENTER: &[u8] = b"\x1b[?1049h\x1b[?25l";
const CLEAR: &[u8] = b"\x1b[2J";
const FRAME: Duration = Duration::from_millis(40);

pub const SHELLSAVER: Shellsaver = Shellsaver::Embedded(Embedded {
    name: "rmatrix",
    draw,
});

pub fn draw() -> crate::Result<()> {
    let resized = Arc::new(AtomicBool::new(false));
    signal_hook::flag::register(SIGWINCH, Arc::clone(&resized))?;
    let stdout = io::stdout();
    let size = winsize()?;
    write_all(&stdout, ENTER)?;
    let mut rain = Rain::new(size.ws_col as usize, size.ws_row as usize, seed());
    let mut frame = Vec::new();
    loop {
        if resized.swap(false, Ordering::SeqCst) {
            let size = winsize()?;
            write_all(&stdout, CLEAR)?;
            rain.resize(size.ws_col as usize, size.ws_row as usize);
        }
        frame.clear();
        rain.step(&mut frame);
        write_all(&stdout, &frame)?;
        std::thread::sleep(FRAME);
    }
}

fn winsize() -> crate::Result<Winsize> {
    match tcgetwinsize(io::stdout()) {
        Ok(size) => Ok(size),
        Err(_) => Err("rmatrix needs a terminal on stdout".into()),
    }
}

fn seed() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|elapsed| elapsed.as_nanos() as u64)
        .unwrap_or(0x9e37_79b9_7f4a_7c15)
        | 1
}

fn write_all(stdout: &impl AsFd, mut bytes: &[u8]) -> crate::Result<()> {
    while !bytes.is_empty() {
        match rustix::io::write(stdout, bytes) {
            Ok(0) => return Err("stdout accepted no bytes".into()),
            Ok(written) => bytes = &bytes[written..],
            Err(rustix::io::Errno::AGAIN) => wait_writable(stdout)?,
            Err(rustix::io::Errno::INTR) => {}
            Err(error) => return Err(error.into()),
        }
    }
    Ok(())
}

fn wait_writable(fd: &impl AsFd) -> crate::Result<()> {
    let mut poll = [event::PollFd::new(fd, PollFlags::OUT)];
    loop {
        match event::poll(&mut poll, None) {
            Ok(_) => return Ok(()),
            Err(rustix::io::Errno::INTR) => continue,
            Err(error) => return Err(error.into()),
        }
    }
}

struct Rng(u64);

impl Rng {
    fn new(seed: u64) -> Self {
        Self(seed | 1)
    }

    fn next(&mut self) -> u64 {
        let mut value = self.0;
        value ^= value << 13;
        value ^= value >> 7;
        value ^= value << 17;
        self.0 = value;
        value
    }

    fn below(&mut self, bound: u64) -> u64 {
        self.next() % bound
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
struct Cell {
    glyph: u8,
    white: bool,
}

const EMPTY: Cell = Cell {
    glyph: 0,
    white: false,
};

struct Stream {
    head: i32,
    length: i32,
    period: u8,
    tick: u8,
    delay: u16,
    active: bool,
}

struct Rain {
    columns: usize,
    rows: usize,
    cells: Vec<Cell>,
    streams: Vec<Stream>,
    rng: Rng,
}

impl Rain {
    fn new(columns: usize, rows: usize, seed: u64) -> Self {
        let mut rain = Self {
            columns,
            rows,
            cells: vec![EMPTY; columns * rows],
            streams: Vec::with_capacity(columns),
            rng: Rng::new(seed),
        };
        for _ in 0..columns {
            let stream = rain.initial_stream();
            rain.streams.push(stream);
        }
        rain
    }

    fn resize(&mut self, columns: usize, rows: usize) {
        self.columns = columns;
        self.rows = rows;
        self.cells = vec![EMPTY; columns * rows];
        self.streams.clear();
        for _ in 0..columns {
            let stream = self.initial_stream();
            self.streams.push(stream);
        }
    }

    fn initial_stream(&mut self) -> Stream {
        let half = (self.rows / 2).max(1) as u64;
        let length = 8 + self.rng.below(half) as i32;
        let head = self.rng.below((self.rows as u64).max(1) * 2) as i32 - self.rows as i32;
        let period = 1 + self.rng.below(3) as u8;
        Stream {
            head,
            length,
            period,
            tick: self.rng.below(period as u64) as u8,
            delay: 0,
            active: false,
        }
    }

    fn respawn_stream(&mut self) -> Stream {
        let half = (self.rows / 2).max(1) as u64;
        let length = 8 + self.rng.below(half) as i32;
        let head = -(self.rng.below(half) as i32) - 1;
        let period = 1 + self.rng.below(3) as u8;
        Stream {
            head,
            length,
            period,
            tick: self.rng.below(period as u64) as u8,
            delay: self.rng.below(half) as u16,
            active: false,
        }
    }

    fn step(&mut self, out: &mut Vec<u8>) {
        if self.columns == 0 || self.rows == 0 {
            return;
        }
        let rows = self.rows as i32;
        let mut color = None;
        for column in 0..self.columns {
            if self.streams[column].delay > 0 {
                self.streams[column].delay -= 1;
                continue;
            }
            if !self.streams[column].active {
                self.streams[column].active = true;
                let head = self.streams[column].head;
                let tail = head - self.streams[column].length + 1;
                for row in tail.max(0)..=head.min(rows - 1) {
                    let glyph = glyph(&mut self.rng);
                    let white = row == head;
                    self.paint(
                        row as usize,
                        column,
                        Cell { glyph, white },
                        out,
                        &mut color,
                    );
                }
                continue;
            }
            if self.streams[column].tick > 0 {
                self.streams[column].tick -= 1;
                let head = self.streams[column].head;
                if (0..rows).contains(&head) && self.rng.below(3) == 0 {
                    let glyph = glyph(&mut self.rng);
                    self.paint(
                        head as usize,
                        column,
                        Cell { glyph, white: true },
                        out,
                        &mut color,
                    );
                }
                continue;
            }
            self.streams[column].tick = self.streams[column].period - 1;
            let old_head = self.streams[column].head;
            let length = self.streams[column].length;
            let old_tail = old_head - length + 1;
            self.streams[column].head += 1;
            let new_head = self.streams[column].head;
            let new_tail = new_head - length + 1;
            if new_tail > rows {
                let stream = self.respawn_stream();
                self.streams[column] = stream;
                continue;
            }
            if (0..rows).contains(&new_head) {
                let glyph = glyph(&mut self.rng);
                self.paint(
                    new_head as usize,
                    column,
                    Cell { glyph, white: true },
                    out,
                    &mut color,
                );
            }
            if (0..rows).contains(&old_head) {
                let glyph = self.cells[old_head as usize * self.columns + column].glyph;
                self.paint(
                    old_head as usize,
                    column,
                    Cell { glyph, white: false },
                    out,
                    &mut color,
                );
            }
            if (0..rows).contains(&old_tail) {
                self.paint(old_tail as usize, column, EMPTY, out, &mut color);
            }
        }
        if color.is_some() {
            out.extend_from_slice(RESET);
        }
    }

    fn paint(
        &mut self,
        row: usize,
        column: usize,
        cell: Cell,
        out: &mut Vec<u8>,
        color: &mut Option<bool>,
    ) {
        let index = row * self.columns + column;
        if self.cells[index] == cell {
            return;
        }
        self.cells[index] = cell;
        write!(out, "\x1b[{};{}H", row + 1, column + 1).unwrap();
        if cell.glyph == 0 {
            out.push(b' ');
            return;
        }
        if *color != Some(cell.white) {
            out.extend_from_slice(if cell.white { WHITE } else { GREEN });
            *color = Some(cell.white);
        }
        out.push(cell.glyph);
    }
}

fn glyph(rng: &mut Rng) -> u8 {
    b'!' + rng.below(90) as u8
}

#[cfg(test)]
#[path = "rmatrix_tests.rs"]
mod tests;
