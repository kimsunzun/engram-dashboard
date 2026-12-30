//! The reader over output cut at every place, and each rule in each state. The rules on a real terminal: `transport/pty.rs`.
// ADR-0579
// ADR-0590

use super::*;

/// The bodies `reads` hold, one reader over all of them.
fn bodies(reads: &[&[u8]]) -> Vec<Vec<u8>> {
    let mut reader = OscReader::new();
    let mut found = Vec::new();
    for bytes in reads {
        reader.read(bytes, |body| found.push(body.to_vec()));
    }
    found
}

/// The flag after each of `reads`.
fn flags(rule: &WorkingRule, reads: &[&[u8]]) -> Vec<bool> {
    let working = Arc::new(AtomicBool::new(false));
    let mut watch = ReportWatch::new(Some(rule.clone()), None, working.clone()).expect("a rule");
    reads
        .iter()
        .map(|bytes| {
            assert!(!watch.look(bytes), "no rule says that it takes input");
            working.load(Ordering::Relaxed)
        })
        .collect()
}

fn signs() -> WorkingRule {
    WorkingRule::title_sign(vec![('\u{25D0}', '\u{25D3}'), ('\u{2800}', '\u{28FF}')])
        .expect("two ordered ranges")
}

/// The body holds characters with the byte 0x9C, which ends a sequence only outside UTF-8.
#[test]
fn a_sequence_cut_at_any_byte_is_read_once_with_either_terminator() {
    let body = "0;\u{2733} \u{25D0} a \u{C9C}".as_bytes();
    assert!(body.contains(&0x9c), "premise");
    for terminator in [&b"\x07"[..], b"\x1b\\"] {
        let output = [&b"\x1b[?25l\x1b]"[..], body, terminator, b"text\x1b[K"].concat();
        for cut in 0..=output.len() {
            let (first, second) = output.split_at(cut);
            assert_eq!(bodies(&[first, second]), [body], "cut at {cut}");
        }
        let single: Vec<&[u8]> = output.chunks(1).collect();
        assert_eq!(bodies(&single), [body], "byte by byte");
    }
}

#[test]
fn every_sequence_of_one_read_is_found() {
    assert_eq!(
        bodies(&[b"\x1b]0;a\x07\x1b]2;b\x1b\\x\x1b]7501;c\x07"]),
        [&b"0;a"[..], b"2;b", b"7501;c"]
    );
}

#[test]
fn a_sequence_over_the_limit_is_dropped_and_one_at_the_limit_is_not() {
    let longest: [(&[u8], usize); 2] = [(b"\x07", 4093), (b"\x1b\\", 4092)];
    for (terminator, longest) in longest {
        for (length, kept) in [(longest, 1), (longest + 1, 0), (3 * longest, 0)] {
            let body = vec![b'x'; length];
            let sequence = [&b"\x1b]"[..], &body, terminator].concat();
            assert_eq!(bodies(&[&sequence]).len(), kept, "{length}");
        }
    }
}

#[test]
fn after_a_dropped_or_broken_sequence_the_next_is_found_in_the_same_read_and_in_a_later_one() {
    let long_unended = [&b"\x1b]0;"[..], &[b'x'; 5000]].concat();
    let long = [&long_unended[..], b"\x07"].concat();
    let good = b"\x1b]0;good\x07";
    let cases: [(&str, &[u8]); 8] = [
        ("over-long", &long),
        ("over-long without an end", &long_unended),
        ("another sequence inside", b"\x1b]0;bad\x1b[31m"),
        ("a new one inside", b"\x1b]0;bad"),
        ("cancelled", b"\x1b]0;bad\x18rest\x07"),
        ("substituted", b"\x1b]0;bad\x1arest\x07"),
        ("an escape before it", b"\x1b"),
        ("an escape in it", b"\x1b]0;bad\x1b"),
    ];
    for (name, bad) in cases {
        let together = [bad, good].concat();
        assert_eq!(bodies(&[&together]), [b"0;good"], "{name}, same read");
        assert_eq!(bodies(&[bad, good]), [b"0;good"], "{name}, next read");
    }
}

#[test]
fn program_status_says_working_for_working_and_blocked_only() {
    let rule = WorkingRule::osc7501();
    for (state, works) in [
        ("working", true),
        ("blocked", true),
        ("idle", false),
        ("done", false),
        ("error", false),
        ("clear", false),
    ] {
        let report = format!("\x1b]7501;state={state}:app=tool\x1b\\");
        // From the other answer, so that a report that is not read shows.
        let before: &[u8] = if works {
            b"\x1b]7501;state=idle\x07"
        } else {
            b"\x1b]7501;state=working\x07"
        };
        assert_eq!(
            flags(&rule, &[before, report.as_bytes()]),
            [!works, works],
            "{state}"
        );
    }
}

#[test]
fn a_program_status_that_is_no_report_of_the_program_changes_nothing() {
    let rule = WorkingRule::osc7501();
    for other in [
        &b"\x1b]7501;state=idle:app=tool:kind=question:id=startup/update\x1b\\"[..],
        b"\x1b]7501;id=a:state=clear\x07",
        b"\x1b]7501;state=clear:id=a b\x07",
        b"\x1b]7501;id=a b:state=clear\x07",
        b"\x1b]7501;state=idle:id=\xff\x07",
        b"\x1b]7501;state=idle:id=\x07",
        b"\x1b]7501;state=idle:id\x07",
        b"\x1b]7501;state=idle: id\t= a\x07",
        b"\x1b]7501;?\x07",
        b"\x1b]7501;app=tool\x07",
        b"\x1b]7501;state=paused\x07",
        b"\x1b]7501;state=id le\x07",
        b"\x1b]7501\x07",
        b"\x1b]75010;state=idle\x07",
        b"\x1b]9;4;0;0\x07",
        b"\x1b]0;state=idle\x07",
    ] {
        assert_eq!(
            flags(&rule, &[b"\x1b]7501;state=working\x07", other]),
            [true, true],
            "{}",
            other.escape_ascii()
        );
    }
}

#[test]
fn a_program_status_is_read_past_unknown_keys_bad_pairs_whitespace_and_a_repeated_state() {
    let rule = WorkingRule::osc7501();
    for report in [
        &b"\x1b]7501;later=1:kind=question:state=blocked:msg=YWJj\x07"[..],
        b"\x1b]7501;junk::=x:state=working\x07",
        b"\x1b]7501;state=idle:state=working\x07",
        b"\x1b]7501;state=working:state=id le\x07",
        b"\x1b]7501; state = working \x07",
        b"\x1b]7501;app = x :\tstate\t=\tblocked\t:msg=YWJj\x07",
    ] {
        assert_eq!(flags(&rule, &[report]), [true], "{}", report.escape_ascii());
    }
}

#[test]
fn a_title_says_working_only_with_a_listed_sign_and_a_space_in_front() {
    let working = "\x1b]0;\u{25D0} Task\x07";
    for (title, works) in [
        ("\u{25D0} Task", true),
        ("\u{25D3} Task", true),
        ("\u{2800} Task", true),
        ("\u{28FF} ", true),
        ("\u{25CF} Task", false),
        ("\u{25D4} Task", false),
        ("\u{27FF} Task", false),
        ("\u{2900} Task", false),
        ("\u{2733} Task", false),
        ("\u{25D0}Task", false),
        ("\u{25D0}", false),
        (" \u{25D0} Task", false),
        ("Task \u{25D0} ", false),
        ("tool", false),
        ("", false),
    ] {
        for number in [0, 2] {
            let report = format!("\x1b]{number};{title}\x1b\\");
            let before = if works { "\x1b]0;x\x07" } else { working };
            assert_eq!(
                flags(&signs(), &[before.as_bytes(), report.as_bytes()]),
                [!works, works],
                "{number};{title}"
            );
        }
    }
    // Not UTF-8 after the sign, and in place of it.
    assert_eq!(
        flags(
            &signs(),
            &[
                b"\x1b]0;\xe2\x97\x90 \xff\xfe\x07",
                b"\x1b]0;\xe2\x97 x\x07"
            ]
        ),
        [true, false]
    );
}

#[test]
fn a_sequence_that_is_no_title_changes_nothing() {
    for other in [
        &b"\x1b]1;icon\x07"[..],
        b"\x1b]0\x07",
        b"\x1b]7501;state=idle\x07",
        b"\x1b]8;;\x1b\\",
        b"\x1b]133;D\x07",
    ] {
        assert_eq!(
            flags(&signs(), &["\x1b]0;\u{25D1} x\x07".as_bytes(), other]),
            [true, true],
            "{}",
            other.escape_ascii()
        );
    }
}

/// The titles of measured runs of claude 2.1.354 behind ConPTY, in their order, with neutral text for the names
///   (docs/research/claude-http-hooks-in-a-terminal-2026-12-29.md).
#[test]
fn the_titles_of_a_measured_run_say_when_it_worked() {
    let run = [
        ("tool", false),
        ("The Tool", false),
        ("\u{2733} The Tool", false),
        ("\u{25D0} The Tool", true),
        ("\u{25D0} Task", true),
        ("\u{2733} Task", false),
        ("\u{25D0} Task", true),
        ("\u{25D1} Task", true),
        ("\u{2733} Task", false),
        ("\u{25D1} Task", true),
        ("\u{2733} Task", false),
        ("", false),
    ];
    let output: Vec<String> = run
        .iter()
        .map(|(title, _)| format!("\x1b[?25l\x1b]0;{title}\x07\x1b[?25h\x1b]7501;?\x07"))
        .collect();
    let reads: Vec<&[u8]> = output.iter().map(|bytes| bytes.as_bytes()).collect();
    let expected: Vec<bool> = run.iter().map(|(_, works)| *works).collect();
    assert_eq!(flags(&signs(), &reads), expected);
}

#[test]
fn a_title_rule_without_a_range_or_with_a_reversed_one_is_refused() {
    assert!(WorkingRule::title_sign(Vec::new()).is_err());
    let why = WorkingRule::title_sign(vec![('a', 'b'), ('\u{25D3}', '\u{25D0}')]).unwrap_err();
    assert!(why.contains("U+25D3 - U+25D0"), "{why}");
    assert!(WorkingRule::title_sign(vec![('*', '*')]).is_ok());
}

// ── "Takes input" ──

fn ready_signs() -> InputReadyRule {
    InputReadyRule::title_sign(vec![('\u{2733}', '\u{2733}'), ('\u{25D0}', '\u{25D3}')])
        .expect("two ordered ranges")
}

/// What each of `reads` answers, and the working flag after it — one reader with both rules.
fn answers(works: Option<WorkingRule>, reads: &[&[u8]]) -> Vec<(bool, bool)> {
    let working = Arc::new(AtomicBool::new(false));
    let mut watch = ReportWatch::new(works, Some(ready_signs()), working.clone()).expect("a rule");
    reads
        .iter()
        .map(|bytes| {
            let takes_input = watch.look(bytes);
            (takes_input, working.load(Ordering::Relaxed))
        })
        .collect()
}

#[test]
fn one_title_is_asked_by_both_rules() {
    let working = "\x1b]0;\u{25D0} Task\x07".as_bytes();
    let idle = "\x1b]0;\u{2733} Task\x07".as_bytes();
    let plain = b"\x1b]0;tool\x07";
    assert_eq!(
        answers(Some(signs()), &[plain, working]),
        [(false, false), (true, true)],
        "a sign in both lists says both"
    );
    assert_eq!(
        answers(Some(signs()), &[plain, idle, working]),
        [(false, false), (true, false), (false, true)],
        "the working rule goes on after the hit of the other"
    );
    assert_eq!(
        answers(
            Some(WorkingRule::osc7501()),
            &[b"\x1b]7501;state=working\x07", idle]
        ),
        [(false, true), (true, true)],
        "two rules on two kinds of sequence"
    );
}

#[test]
fn a_ready_sign_cut_over_two_reads_is_reported_once_by_the_read_that_ends_it() {
    let output = "\x1b[?25l\x1b]0;\u{2733} Task\x1b\\".as_bytes();
    for cut in 0..output.len() {
        let (first, second) = output.split_at(cut);
        assert_eq!(
            answers(None, &[first, second]),
            [(false, false), (true, false)],
            "cut at {cut}"
        );
    }
}

#[test]
fn only_the_first_ready_title_is_reported() {
    let ready = "\x1b]0;\u{2733} Task\x07";
    let twice = ready.repeat(2);
    assert_eq!(
        answers(
            None,
            &[
                twice.as_bytes(),
                ready.as_bytes(),
                b"\x1b]0;x\x07",
                ready.as_bytes()
            ]
        ),
        [
            (true, false),
            (false, false),
            (false, false),
            (false, false)
        ]
    );
}

#[test]
fn a_title_without_the_sign_and_a_space_in_front_is_not_ready() {
    for other in [
        "\x1b]0;tool\x07",
        "\x1b]0;\x07",
        "\x1b]0;\u{2733}Task\x07",
        "\x1b]0;\u{2733}\x07",
        "\x1b]0;Task \u{2733} \x07",
        "\x1b]0;\u{2732} Task\x07",
        "\x1b]1;\u{2733} Task\x07",
        "\x1b]7501;state=idle\x07",
        "\u{2733} Task",
        "\x1b]0;\u{2733} Task",
    ] {
        assert_eq!(
            answers(None, &[other.as_bytes()]),
            [(false, false)],
            "{other:?}"
        );
    }
}

#[test]
fn without_a_rule_nothing_reads_the_output() {
    assert!(ReportWatch::new(None, None, Arc::default()).is_none());
}

#[test]
fn a_ready_rule_is_checked_like_the_title_rule() {
    assert!(InputReadyRule::title_sign(Vec::new()).is_err());
    let why = InputReadyRule::title_sign(vec![('\u{25D3}', '\u{25D0}')]).unwrap_err();
    assert!(why.contains("U+25D3 - U+25D0"), "{why}");
}
