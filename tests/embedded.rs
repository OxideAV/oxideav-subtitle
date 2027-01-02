//! Container payloads carry their timing on the packet.
use oxideav_core::{
    CodecId, CodecParameters, CodecTag, Error, Frame, Packet, RuntimeContext, Segment, SubtitleCue,
    TimeBase,
};
use oxideav_subtitle::codec::{make_decoder, make_encoder};

fn cue(id: &str, tag: Option<&str>, data: &[u8]) -> SubtitleCue {
    let mut p = CodecParameters::subtitle(CodecId::new(id));
    p.tag = tag.map(CodecTag::matroska);
    let mut d = make_decoder(&p).unwrap();
    let mut packet = Packet::new(2, TimeBase::new(1, 90_000), data.to_vec());
    packet.pts = Some(18_000);
    packet.duration = Some(45_000);
    d.send_packet(&packet).unwrap();
    let Frame::Subtitle(c) = d.receive_frame().unwrap() else {
        panic!()
    };
    assert_eq!((c.start_us, c.end_us), (200_000, 700_000));
    c
}

#[test]
fn timed_text_uses_byte_count_and_preserves_literal_angle_brackets() {
    let c = cue("mov_text", None, b"\0\x0b<i>X</i>\r\nY\0\0\0\x08styl");
    assert!(
        matches!(&c.segments[..],[Segment::Text(t), Segment::LineBreak, Segment::Text(y)] if t=="<i>X</i>" && y=="Y")
    );
    for data in [
        &b"\0\x04\xfe\xff\x96\xea"[..],
        &b"\0\x04\xff\xfe\xea\x96"[..],
        &b"\0\x03\xe9\x9b\xaa"[..],
    ] {
        let c = cue("mov_text", None, data);
        assert!(matches!(&c.segments[..],[Segment::Text(t)] if t=="雪"));
    }
    let c = cue("mov_text", None, b"\0\x03\nx\n");
    assert!(
        matches!(&c.segments[..],[Segment::LineBreak,Segment::Text(t),Segment::LineBreak] if t=="x")
    );
}

#[test]
fn timed_text_is_decode_only_and_clear_samples_produce_no_frame() {
    let p = CodecParameters::subtitle(CodecId::new("mov_text"));
    let mut ctx = RuntimeContext::new();
    oxideav_subtitle::register(&mut ctx);
    assert!(ctx.codecs.has_decoder(&p.codec_id));
    assert!(!ctx.codecs.has_encoder(&p.codec_id));
    assert!(make_encoder(&p).is_err());
    let mut d = make_decoder(&p).unwrap();
    for sample in [vec![], vec![1], vec![0, 2, 65]] {
        assert!(
            d.send_packet(&Packet::new(0, TimeBase::MICROS, sample))
                .is_err()
        );
    }
    d.send_packet(&Packet::new(0, TimeBase::MICROS, vec![0, 0]))
        .unwrap();
    assert!(matches!(d.receive_frame(), Err(Error::NeedMore)));
}

#[test]
fn matroska_blocks_keep_markup_and_webm_strips_only_the_header() {
    for (id, tag, bytes) in [
        ("subrip", "S_TEXT/UTF8", &b"<i>x</i>"[..]),
        ("webvtt", "S_TEXT/WEBVTT", &b"<i>x</i>"[..]),
        (
            "webvtt",
            "D_WEBVTT/CAPTIONS",
            &b"id\r\nsize:60%\r\n<i>x</i>"[..],
        ),
        ("webvtt", "D_WEBVTT/SUBTITLES", &b"\n\n<i>x</i>"[..]),
    ] {
        let c = cue(id, Some(tag), bytes);
        assert!(
            matches!(&c.segments[..],[Segment::Italic(children)] if matches!(&children[..], [Segment::Text(x)] if x=="x"))
        );
    }
    let mut p = CodecParameters::subtitle(CodecId::new("webvtt"));
    p.tag = Some(CodecTag::matroska("D_WEBVTT/SUBTITLES"));
    assert!(
        make_decoder(&p)
            .unwrap()
            .send_packet(&Packet::new(0, TimeBase::MICROS, b"id\n".to_vec()))
            .is_err()
    );
}
