use super::*;

fn screen(profile: &str) -> Screen {
    let options = Options::load().unwrap();
    let choice = Choice::of_profile(&options, profile).unwrap();
    Screen::new(options, choice)
}

fn text(key: &str) -> Key {
    Key::Text(key.to_owned())
}

/// Stand on the row called `name`.
fn go(screen: &mut Screen, name: &str) {
    screen.at = screen
        .rows
        .iter()
        .position(|row| screen.of(row).0 == name)
        .unwrap();
}

/// A line without its colours.
fn plain(line: &str) -> String {
    let mut out = String::new();
    let mut rest = line;
    while let Some((before, after)) = rest.split_once('\x1b') {
        out.push_str(before);
        rest = after.split_once('m').map_or("", |(_, rest)| rest);
    }
    out.push_str(rest);
    out
}

#[test]
fn a_screen_is_the_size_it_was_asked_for_wherever_it_stands() {
    let mut screen = screen("fast");
    for (rows, columns) in [(24, 80), (50, 200), (12, 40), (7, 20)] {
        screen.at = 1;
        for _ in 0..screen.rows.len() {
            let lines = screen.draw(rows, columns);
            assert_eq!(lines.len(), rows, "{rows}x{columns}");
            let widest = lines.iter().map(|line| plain(line).chars().count()).max();
            assert!(widest <= Some(columns), "{widest:?} of {columns}");
            let name = screen.of(&screen.row()).0;
            let shown: String = name.chars().take(columns - 5).collect();
            assert!(
                lines
                    .iter()
                    .any(|line| line.starts_with("\x1b[7m") && plain(line).contains(&shown)),
                "{name} is not shown at {rows}x{columns}"
            );
            let _ = screen.press(&Key::Down);
        }
    }
}

#[test]
fn every_flag_and_boot_option_is_listed() {
    let mut screen = screen("max");
    let all = screen.rows.len() + FRAME + REASON;
    let lines: Vec<String> = screen.draw(all, 120).iter().map(|l| plain(l)).collect();
    let options = screen.options();
    let names = options.file.flags.iter().map(|flag| &flag.name);
    for name in names.chain(options.boot.iter().map(|option| &option.name)) {
        assert!(lines.iter().any(|line| line.contains(name)), "{name}");
    }
}

#[test]
fn a_changed_flag_is_marked_and_the_claim_said_to_be_gone() {
    let mut screen = screen("present");
    assert!(
        screen.standing().contains("level present"),
        "{}",
        screen.standing()
    );
    go(&mut screen, "smt");
    let _ = screen.press(&Key::Right);
    assert!(
        screen.standing().contains("no claim"),
        "{}",
        screen.standing()
    );
    let lines = screen.draw(80, 100);
    assert!(lines.iter().any(|line| plain(line).contains("* smt")));
    let _ = screen.press(&text("r"));
    assert!(
        screen.standing().contains("level present"),
        "{}",
        screen.standing()
    );
}

#[test]
fn a_boot_option_is_given_typed_and_taken_away() {
    let mut screen = screen("fast");
    go(&mut screen, "ferrix.root");
    let _ = screen.press(&Key::Enter);
    let _ = screen.press(&text("tmpfsq"));
    let _ = screen.press(&Key::Backspace);
    let _ = screen.press(&Key::Enter);
    assert_eq!(screen.choice().boot("ferrix.root"), Some("tmpfs"));
    let _ = screen.press(&Key::Enter);
    let _ = screen.press(&text(" b"));
    let _ = screen.press(&Key::Enter);
    assert_eq!(
        screen.choice().boot("ferrix.root"),
        Some("tmpfs"),
        "two words are refused"
    );
    let _ = screen.press(&text("r"));
    assert_eq!(screen.choice().boot("ferrix.root"), None);
    go(&mut screen, "ferrix.fbcon");
    let _ = screen.press(&Key::Right);
    assert_eq!(screen.choice().boot("ferrix.fbcon"), Some(GIVEN));
    assert!(
        screen.standing().contains("ferrix.fbcon"),
        "fast does not permit it"
    );
    let _ = screen.press(&Key::Right);
    assert_eq!(screen.choice().boot("ferrix.fbcon"), None);
}

#[test]
fn leaving_with_something_not_kept_is_asked_twice() {
    let mut screen = screen("fast");
    assert_eq!(screen.press(&text("q")), Outcome::Leave);
    go(&mut screen, "smt");
    let _ = screen.press(&Key::Right);
    assert_eq!(screen.press(&Key::Escape), Outcome::Stay);
    let _ = screen.press(&Key::Up);
    assert_eq!(
        screen.press(&text("q")),
        Outcome::Stay,
        "a key between asks anew"
    );
    assert_eq!(screen.press(&text("q")), Outcome::Leave);
    assert_eq!(screen.press(&text("s")), Outcome::Keep);
    screen.kept("file");
    assert_eq!(screen.press(&text("q")), Outcome::Leave);
}

#[test]
fn a_word_is_found_from_where_it_stands_and_round() {
    let mut screen = screen("fast");
    for expected in ["kernel_memory", "kernel_memory"] {
        let _ = screen.press(&text("/"));
        let _ = screen.press(&text("k16"));
        let _ = screen.press(&Key::Enter);
        assert_eq!(screen.of(&screen.row()).0, expected);
    }
}

#[test]
fn keys_are_read_from_a_terminal_s_bytes() {
    assert_eq!(Key::read(b""), None);
    assert_eq!(Key::read(b"\x1b"), Some(Key::Escape));
    assert_eq!(Key::read(b"\x1b[A"), Some(Key::Up));
    assert_eq!(Key::read(b"\x1b[200~"), None);
    assert_eq!(Key::read(b"q"), Some(text("q")));
    assert_eq!(Key::read(b"\x01"), None);
}
