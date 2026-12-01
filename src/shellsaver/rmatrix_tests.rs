use super::*;

fn cursor_move(bytes: &[u8]) -> Option<usize> {
    let rest = bytes.strip_prefix(b"\x1b[")?;
    let mut index = 0;
    let mut row_digits = 0;
    while index < rest.len() && rest[index].is_ascii_digit() {
        index += 1;
        row_digits += 1;
    }
    if row_digits == 0 || rest.get(index) != Some(&b';') {
        return None;
    }
    index += 1;
    let mut column_digits = 0;
    while index < rest.len() && rest[index].is_ascii_digit() {
        index += 1;
        column_digits += 1;
    }
    if column_digits == 0 || rest.get(index) != Some(&b'H') {
        return None;
    }
    Some(2 + index + 1)
}

fn positions(frame: &[u8]) -> Vec<(usize, usize)> {
    let mut found = Vec::new();
    let mut index = 0;
    while index < frame.len() {
        if let Some(length) = cursor_move(&frame[index..]) {
            let body = std::str::from_utf8(&frame[index + 2..index + length - 1]).unwrap();
            let (row, column) = body.split_once(';').unwrap();
            found.push((row.parse().unwrap(), column.parse().unwrap()));
            index += length;
        } else {
            index += 1;
        }
    }
    found
}

#[test]
fn frames_stay_inside_the_terminal() {
    let mut rain = Rain::new(80, 24, 1);
    let mut frame = Vec::new();
    for _ in 0..200 {
        frame.clear();
        rain.step(&mut frame);
        for (row, column) in positions(&frame) {
            assert!((1..=24).contains(&row), "row {row} outside 24");
            assert!((1..=80).contains(&column), "column {column} outside 80");
        }
    }
    rain.resize(20, 5);
    for _ in 0..200 {
        frame.clear();
        rain.step(&mut frame);
        for (row, column) in positions(&frame) {
            assert!((1..=5).contains(&row), "row {row} outside 5");
            assert!((1..=20).contains(&column), "column {column} outside 20");
        }
    }
}

#[test]
fn frames_use_only_rain_bytes() {
    let mut rain = Rain::new(80, 24, 2);
    let mut frame = Vec::new();
    for _ in 0..200 {
        frame.clear();
        rain.step(&mut frame);
        assert!(!frame.contains(&b'\n'), "frame contains a newline");
        assert!(!frame.contains(&b'\r'), "frame contains a carriage return");
        painted(&frame);
    }
}

type Painted = (usize, usize, u8, Option<bool>);

fn painted(frame: &[u8]) -> (Vec<Painted>, bool) {
    let mut cells = Vec::new();
    let mut position = None;
    let mut color = None;
    let mut saw_color = false;
    let mut index = 0;
    while index < frame.len() {
        let rest = &frame[index..];
        if let Some(length) = cursor_move(rest) {
            let body = std::str::from_utf8(&rest[2..length - 1]).unwrap();
            let (row, column) = body.split_once(';').unwrap();
            position = Some((
                row.parse::<usize>().unwrap() - 1,
                column.parse::<usize>().unwrap() - 1,
            ));
            index += length;
        } else if rest.starts_with(b"\x1b[32m") {
            color = Some(false);
            saw_color = true;
            index += 5;
        } else if rest.starts_with(b"\x1b[37m") {
            color = Some(true);
            saw_color = true;
            index += 5;
        } else if rest.starts_with(b"\x1b[0m") {
            color = None;
            index += 4;
        } else {
            let (row, column) = position.expect("glyph without a cursor position");
            let byte = frame[index];
            if byte == b' ' {
                cells.push((row, column, 0, None));
            } else {
                assert!((b'!'..=b'z').contains(&byte), "unexpected byte {byte:#x}");
                cells.push((
                    row,
                    column,
                    byte,
                    Some(color.expect("glyph without a color")),
                ));
            }
            position = Some((row, column + 1));
            index += 1;
        }
    }
    (cells, saw_color)
}

#[test]
fn later_frames_write_only_changes() {
    let mut rain = Rain::new(80, 24, 3);
    let mut frame = Vec::new();
    rain.step(&mut frame);
    for _ in 0..200 {
        let before = rain.cells.clone();
        frame.clear();
        rain.step(&mut frame);
        let mut changed = Vec::new();
        for row in 0..rain.rows {
            for column in 0..rain.columns {
                let index = row * rain.columns + column;
                if rain.cells[index] != before[index] {
                    changed.push((row, column));
                }
            }
        }
        changed.sort_unstable();
        let (painted, saw_color) = painted(&frame);
        let mut emitted: Vec<_> = painted
            .iter()
            .map(|&(row, column, _, _)| (row, column))
            .collect();
        emitted.sort_unstable();
        assert_eq!(emitted, changed, "frame does not match the changed cells");
        for (row, column, glyph, white) in painted {
            let cell = rain.cells[row * rain.columns + column];
            assert_eq!(cell.glyph, glyph, "glyph mismatch at {row},{column}");
            if glyph != 0 {
                assert_eq!(
                    Some(cell.white),
                    white,
                    "color mismatch at {row},{column}"
                );
            }
        }
        if saw_color {
            assert!(frame.ends_with(RESET), "frame does not end in default SGR");
        }
    }
}

#[test]
fn zero_size_draws_nothing() {
    let mut rain = Rain::new(0, 0, 4);
    let mut frame = Vec::new();
    for _ in 0..200 {
        frame.clear();
        rain.step(&mut frame);
        assert!(frame.is_empty(), "zero size wrote {} bytes", frame.len());
    }
}

#[test]
fn exiting_streams_leave_no_stale_cells() {
    for (columns, rows, seed) in [(1, 12, 5), (3, 24, 7), (5, 5, 11), (2, 40, 13)] {
        let mut rain = Rain::new(columns, rows, seed);
        let mut frame = Vec::new();
        let mut active = vec![false; columns];
        let mut respawns = 0;
        for _ in 0..500 {
            frame.clear();
            rain.step(&mut frame);
            for (column, was_active) in active.iter_mut().enumerate() {
                let stream = &rain.streams[column];
                if *was_active && !stream.active {
                    respawns += 1;
                }
                *was_active = stream.active;
                let visible = if stream.active && stream.delay == 0 {
                    let tail = (stream.head - stream.length + 1).max(0);
                    let head = stream.head.min(rows as i32 - 1);
                    (tail..=head).collect::<Vec<_>>()
                } else {
                    Vec::new()
                };
                for row in 0..rows {
                    let index = row * columns + column;
                    if rain.cells[index] != EMPTY {
                        assert!(
                            visible.contains(&(row as i32)),
                            "row {row} column {column} is stale with head {} length {} delay {} active {}",
                            stream.head,
                            stream.length,
                            stream.delay,
                            stream.active
                        );
                    }
                }
            }
        }
        assert!(respawns > 0, "{columns}x{rows} never respawned");
    }
}
