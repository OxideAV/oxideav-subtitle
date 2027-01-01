//! Exercise every registered codec through both the packet API and its muxer.
use oxideav_core::{
    CodecId, CodecParameters, CodecRegistry, ContainerRegistry, Error, Frame, MediaType,
    NullCodecResolver, Segment, StreamInfo, SubtitleCue, TimeBase,
};
use std::io::{self, Cursor, Seek, SeekFrom, Write};
use std::sync::{Arc, Mutex};

#[derive(Default, Clone)]
struct Output(Arc<Mutex<Cursor<Vec<u8>>>>);
impl Write for Output {
    fn write(&mut self, buf: &[u8]) -> io::Result<usize> {
        self.0.lock().unwrap().write(buf)
    }
    fn flush(&mut self) -> io::Result<()> {
        Ok(())
    }
}
impl Seek for Output {
    fn seek(&mut self, pos: SeekFrom) -> io::Result<u64> {
        self.0.lock().unwrap().seek(pos)
    }
}

fn roundtrip(codec: &str, format: &str) -> oxideav_core::Result<()> {
    let mut codecs = CodecRegistry::new();
    oxideav_subtitle::register_codecs(&mut codecs);
    let mut containers = ContainerRegistry::new();
    oxideav_subtitle::register_containers(&mut containers);
    let params = CodecParameters::subtitle(CodecId::new(codec));
    let mut enc = codecs.first_encoder(&params)?;
    let mut dec = codecs.first_decoder(&params)?;
    assert_eq!(enc.codec_id(), &params.codec_id);
    assert_eq!(dec.codec_id(), &params.codec_id);
    assert_eq!(enc.output_params().media_type, MediaType::Subtitle);
    assert!(matches!(enc.receive_packet(), Err(Error::NeedMore)));
    assert!(matches!(dec.receive_frame(), Err(Error::NeedMore)));
    let stream = StreamInfo {
        index: 0,
        time_base: TimeBase::MICROS,
        duration: None,
        start_time: None,
        params: enc.output_params().clone(),
    };
    let dst = Output::default();
    let mut mux = containers.open_muxer(format, Box::new(dst.clone()), &[stream])?;
    assert_eq!(mux.format_name(), format);
    mux.write_header()?;
    for (start, text) in [(1_000_000, "First"), (5_000_000, "Second")] {
        let frame = Frame::Subtitle(SubtitleCue {
            start_us: start,
            end_us: start + 2_000_000,
            segments: vec![Segment::Text(text.into())],
            ..SubtitleCue::default()
        });
        enc.send_frame(&frame)?;
        let mut packet = enc.receive_packet()?;
        assert_eq!(packet.pts, Some(start));
        assert_eq!(packet.duration, Some(2_000_000));
        assert!(packet.flags.keyframe);
        mux.write_packet(&packet)?;
        packet.time_base = TimeBase::new(1, 90000);
        packet.pts = Some(45000);
        packet.duration = Some(135000);
        dec.send_packet(&packet)?;
        dec.reset()?;
        assert!(matches!(dec.receive_frame(), Err(Error::NeedMore)));
        dec.send_packet(&packet)?;
        let Frame::Subtitle(cue) = dec.receive_frame()? else {
            panic!()
        };
        assert_eq!(oxideav_subtitle::ir::plain_text(&cue.segments), text);
        assert_eq!((cue.start_us, cue.end_us), (500_000, 2_000_000));
    }
    enc.flush()?;
    dec.flush()?;
    assert!(matches!(dec.receive_frame(), Err(Error::Eof)));
    mux.write_trailer()?;
    drop(mux);
    let bytes = dst.0.lock().unwrap().get_ref().clone();
    let mut dmx =
        containers.open_demuxer(format, Box::new(Cursor::new(bytes)), &NullCodecResolver)?;
    assert_eq!(dmx.format_name(), format);
    let info = &dmx.streams()[0];
    assert_eq!(info.params.codec_id.as_str(), codec);
    assert_eq!(info.params.media_type, MediaType::Subtitle);
    let mut decoder = codecs.first_decoder(&info.params)?;
    for (start, text) in [(1_000_000, "First"), (5_000_000, "Second")] {
        let next = dmx.next_packet()?;
        decoder.send_packet(&next)?;
        let Frame::Subtitle(cue) = decoder.receive_frame()? else {
            panic!()
        };
        assert_eq!(oxideav_subtitle::ir::plain_text(&cue.segments), text);
        assert_eq!(cue.start_us, start);
    }
    assert!(matches!(dmx.next_packet(), Err(Error::Eof)));
    assert_eq!(dmx.seek_to(0, 3_000_000)?, 1_000_000);
    assert_eq!(dmx.next_shared_packet()?.pts, Some(1_000_000));
    assert_eq!(dmx.seek_to(0, 5_000_000)?, 5_000_000);
    assert_eq!(dmx.next_packet()?.pts, Some(5_000_000));
    Ok(())
}

macro_rules! check {
    ($($id:ident),*) => { $(
        #[test]
        fn $id() -> oxideav_core::Result<()> {
            let id = stringify!($id);
            roundtrip(id, if id == "subrip" { "srt" } else { id })
        }
    )* };
}
check!(
    subrip, webvtt, microdvd, mpl2, mpsub, vplayer, pjs, aqtitle, jacosub, realtext, subviewer1,
    subviewer2, ttml, sami, ebu_stl
);
