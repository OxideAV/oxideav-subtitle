//! Hostile-input hardening: every text-subtitle parser must degrade to a
//! typed `Err` (or an empty/partial track) on malformed, truncated, and
//! multi-byte-boundary input — it must NEVER panic.
//!
//! This is a bounded, deterministic no-panic sweep (a fast in-tree fuzzer):
//! a fixed corpus of adversarial byte strings — token soup, truncations at
//! every length, and multi-byte UTF-8 / invalid-byte injections at every
//! offset — is fed through each `parse` entry point under `catch_unwind`.
//!
//! Regression anchor: two char-boundary slice panics (`ass_script::keyword`
//! and `microdvd::parse_bgr`) were caught by this style of sweep; the
//! curated seeds below include their triggering shapes so the guard stays
//! meaningful even at the reduced (CI-fast) corpus size.

use std::panic::{AssertUnwindSafe, catch_unwind};

use oxideav_subtitle::{
    aqtitle, ass_event, ass_script, ass_style_row, ebu_stl, jacosub, microdvd, mpl2, mpsub, pjs,
    realtext, sami, srt, subviewer1, subviewer2, ttml, vplayer, webvtt,
};

type ParseFn = fn(&[u8]);

fn parsers() -> Vec<(&'static str, ParseFn)> {
    vec![
        ("srt", |b| {
            let _ = srt::parse(b);
        }),
        ("webvtt", |b| {
            let _ = webvtt::parse(b);
        }),
        ("microdvd", |b| {
            let _ = microdvd::parse(b);
        }),
        ("mpl2", |b| {
            let _ = mpl2::parse(b);
        }),
        ("mpsub", |b| {
            let _ = mpsub::parse(b);
        }),
        ("vplayer", |b| {
            let _ = vplayer::parse(b);
        }),
        ("pjs", |b| {
            let _ = pjs::parse(b);
        }),
        ("aqtitle", |b| {
            let _ = aqtitle::parse(b);
        }),
        ("jacosub", |b| {
            let _ = jacosub::parse(b);
        }),
        ("realtext", |b| {
            let _ = realtext::parse(b);
        }),
        ("subviewer1", |b| {
            let _ = subviewer1::parse(b);
        }),
        ("subviewer2", |b| {
            let _ = subviewer2::parse(b);
        }),
        ("ttml", |b| {
            let _ = ttml::parse(b);
        }),
        ("sami", |b| {
            let _ = sami::parse(b);
        }),
        ("ebu_stl", |b| {
            let _ = ebu_stl::parse(b);
        }),
        ("ass", |b| {
            let _ = ass_script::parse(b);
        }),
    ]
}

/// Fragments that steer mutations onto the interesting branches of each
/// format (timing lines, tag openers, colour runs, section headers).
const SEED_STRINGS: &[&str] = &[
    "",
    "\u{FEFF}",
    "WEBVTT\n\n00:00:01.000 --> 00:00:02.000\n<v Bob>hi <c.y>x</c></v>\n",
    "WEBVTT\n\nSTYLE\n::cue(.y){color:red}\n\nREGION\nid=r width=40%\n",
    "1\n00:00:01,000 --> 00:00:02,000\n<i>hi</i>\n",
    "{1}{2}25\n{25}{75}{y:i}{c:$aébcd}{f:Arial}hi\n",
    "[0][10]Hello\n[10][20]World\n",
    "0:00:01.00,0:00:02.00\nText here\n",
    "[Script Info]\né lead\nTitle: T\n\n[V4+ Styles]\nFormat: Name, Fontname\nStyle: D,Arial\n\n[Events]\nDialogue: 0,0:00:01.00,0:00:02.00,D,,0,0,0,,{\\b1}hi{\\r}\n",
    "<sami><body><sync start=100><p class=x>hi</p></sync></body></sami>",
    "<tt><body><div><p begin=\"1s\" end=\"2s\">hi<br/><span tts:color=\"red\">x</span></p></div></body></tt>",
    "<window><time begin=\"1\"/>hi</window>",
    "#J 1.0 3.0 D hi\n",
    "0000 0001 hi\n",
    "position:50% line:90%,end align:center vertical:rl",
    // Colours one or two digits short of `#RGB` / `#RRGGBB`: injecting a
    // two-byte character gives them the right length in bytes.
    "1\n00:00:01,000 --> 00:00:02,000\n<font color=\"#ffff\">a</font><font color=\"#f\">b</font>\n",
    "WEBVTT\n\nSTYLE\n::cue(.y){color:#ffff;background-color:#f}\n\n00:01.000 --> 00:02.000\nhi\n",
    "<sami><body><sync start=100><p class=x><font color=\"#ffff\">a</font><font color=\"#f\">b</font></p></sync></body></sami>",
    "<tt><body><div><p begin=\"00:00:01.123456\" end=\"00:00:02.5\"><span tts:color=\"#ffff\">a</span><span tts:color=\"#f\">b</span></p></div></body></tt>",
    // RealText bare attribute values: the second byte of `à` (0xA0) read
    // as a `char` is a no-break space, which used to end the value inside
    // the character.
    "<window><time begin=à1 end=2/>hi <font color=à>x</font></window>",
    // Timestamps whose fields are valid numbers but whose sum leaves the
    // `i64` range: one per format that adds them up.
    "1\n4294967295:00:00,000 --> 4294967295:00:01,000\nhi\n",
    "WEBVTT\n\n4294967295:00:00.000 --> 4294967295:00:01.000\nhi\n",
    "4294967295:00:00:hi\n",
    "00:9223372036854775807:00.0\nhi\n\n9223372036854775807:00:00\nyo\n",
    "00:9223372036854775807:00.00,00:00:02.00\nhi\n",
    "<window><time begin=\"9223372036854775807:00:00\"/>a<time begin=\"1e300\" dur=\"1e300\"/>b</window>",
    "1e300 1\nhi\n\n1e300 1e300\nyo\n",
    "[9223372036854775807][9223372036854775807]hi\n[-9223372036854775808][9223372036854775807]yo\n",
    "[Events]\nFormat: Start, End, Text\nDialogue: 9223372036854775807:00:00.00,0:00:02.00,hi\n",
    "#TIMERES 4294967295\n@9223372036854775:00:00.00 9223372036854775:00:01.00 D hi\n",
    "#SHIFT 9223372036854775807\n@0:00:01.00 0:00:02.00 D hi\n",
    "<sami><body><sync start=9223372036854775807><p>hi</p></sync></body></sami>",
    "-->> 9223372036854775807\nhi\n",
    "<tt><body><div begin=\"1s\"><p begin=\"1e300s\" dur=\"1e300s\">a<span begin=\"1e300s\">b</span></p><p begin=\"9223372036854775807:00:00\">c</p></div></body></tt>",
    "\\N\\h{\\pos(0,0)}{\\t(0,1,\\frz9)}{\\clip(m 0 0 l 1 1)}{\\fad(1,1)}",
    "é😀€\u{FEFF}\u{0}\u{7}",
];

fn build_corpus() -> Vec<Vec<u8>> {
    let mut corpus: Vec<Vec<u8>> = Vec::new();
    let inject: &[&[u8]] = &[
        "é".as_bytes(),
        "😀".as_bytes(),
        &[0xFF],
        &[0x00],
        &[0xC0],
        &[0x80, 0x80],
    ];
    for seed in SEED_STRINGS {
        let b = seed.as_bytes();
        // truncation at every length
        for len in 0..=b.len() {
            corpus.push(b[..len].to_vec());
        }
        // multi-byte / invalid-byte injection at every offset
        for i in 0..=b.len() {
            for mb in inject {
                let mut m = b[..i].to_vec();
                m.extend_from_slice(mb);
                m.extend_from_slice(&b[i..]);
                corpus.push(m);
            }
        }
    }
    // solid single-byte runs (binary formats + degenerate delimiters)
    for byte in 0u16..=255 {
        corpus.push(vec![byte as u8; 32]);
    }
    // pathological large inputs (unbounded-loop / OOM guards)
    corpus.push(b"A".repeat(100_000));
    corpus.push(b"00:00:01.000 --> 00:00:02.000\n".repeat(2000).to_vec());
    corpus.push(b"{".repeat(50_000));
    corpus
}

#[test]
fn no_parser_panics_on_hostile_input() {
    let corpus = build_corpus();
    let parsers = parsers();
    let mut panicked: Vec<String> = Vec::new();
    // Silence the default panic hook so caught panics don't spam the log.
    let prev = std::panic::take_hook();
    std::panic::set_hook(Box::new(|_| {}));
    for (name, f) in &parsers {
        for input in &corpus {
            let inp = input.as_slice();
            if catch_unwind(AssertUnwindSafe(|| f(inp))).is_err() {
                let hex: String = input.iter().take(48).map(|b| format!("{b:02x}")).collect();
                panicked.push(format!("{name}: {} bytes [{hex}]", input.len()));
                break; // one report per parser is enough
            }
        }
    }
    std::panic::set_hook(prev);
    assert!(
        panicked.is_empty(),
        "parser(s) panicked on hostile input:\n{}",
        panicked.join("\n")
    );
}

/// The ASS row helpers are public on their own, so they see lines that
/// `ass_script::parse` would have filtered. A multi-byte character lying
/// across the end of the keyword (`"Dialogu"` is seven bytes, `é` covers
/// bytes 7 and 8, `"Dialogue"` is eight long) used to be cut in half.
#[test]
fn ass_row_helpers_survive_a_character_across_the_keyword_end() {
    let event_format = ["Start", "End", "Text"];
    for line in [
        "Dialogué: 0:00:01.00,0:00:02.00,hi",
        "Commené: 0:00:01.00,0:00:02.00,hi",
        "Dialogu😀",
    ] {
        let _ = ass_event::parse_event(line, &event_format);
    }
    let style_format = ["Name", "Fontname"];
    for line in ["Stylé: D,Arial", "Styl😀", "Formaé: Name, Fontname"] {
        let _ = ass_style_row::parse_style_row(line, &style_format, false);
        let _ = ass_style_row::parse_format(line);
    }
}

/// An hour count too large for the centisecond total is no timestamp;
/// it used to overflow the multiplication.
#[test]
fn ass_time_with_an_absurd_hour_count_is_refused() {
    assert_eq!(ass_event::parse_time("0:00:01.50"), Some(150));
    assert_eq!(ass_event::parse_time("1:02:03.04"), Some(372_304));
    assert_eq!(ass_event::parse_time("9223372036854775807:00:00.00"), None);
    assert_eq!(ass_event::parse_time("92233720368547758:00:00.00"), None);
}

/// Sums that overflow give no cue (or a clamped one), and the cues around
/// them are kept.
#[test]
fn overflowing_timestamps_do_not_take_the_neighbours_down() {
    let t = srt::parse(
        b"1\n4294967295:00:00,000 --> 4294967295:00:01,000\nbad\n\n\
          2\n00:00:01,000 --> 00:00:02,000\ngood\n",
    )
    .expect("srt parses");
    assert_eq!(t.cues.len(), 1);
    assert_eq!(t.cues[0].start_us, 1_000_000);

    let t = mpl2::parse(b"[9223372036854775807][9223372036854775807]far\n[10][20]near\n")
        .expect("mpl2 parses");
    assert_eq!(t.cues.len(), 2);
    assert_eq!(t.cues[0].start_us, i64::MAX);
    assert_eq!(t.cues[1].start_us, 1_000_000);
    assert_eq!(t.cues[1].end_us, 2_000_000);
}

/// SAMI used to lower-case the rest of the file once per `<SYNC>`. The
/// timing of that is not asserted here; the cues are.
#[test]
fn sami_many_syncs_keep_their_bodies() {
    let mut doc = String::from("<SAMI><BODY>");
    for i in 0..2000 {
        doc.push_str(&format!("<SYNC Start={}><P>line {i}</P>", i * 1000));
    }
    doc.push_str("</BODY></SAMI>");
    let t = sami::parse(doc.as_bytes()).expect("sami parses");
    assert_eq!(t.cues.len(), 2000);
    assert_eq!(t.cues[0].start_us, 0);
    assert_eq!(t.cues[0].end_us, 1_000_000);
    assert_eq!(t.cues[1999].start_us, 1_999_000_000);
}
