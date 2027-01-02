//! `Decoder` / `Encoder` implementations for SRT, WebVTT, TTML, SAMI and EBU STL.
//!
//! The decoder consumes a single `Packet` carrying the cue text in its
//! format's natural form and emits a [`Frame::Subtitle`] with the fully
//! parsed cue. The encoder is the mirror. In both directions the
//! per-packet layout matches the companion container. Decoding also
//! supports timed text blocks from Matroska, WebM and MP4.

use std::collections::VecDeque;

use oxideav_core::{CodecId, CodecParameters, Error, Frame, MediaType, Packet, Result, TimeBase};
use oxideav_core::{Decoder, Encoder};

use crate::{ebu_stl, sami, srt, ttml, webvtt};

pub const SRT_CODEC_ID: &str = "subrip";
pub const MOV_TEXT_CODEC_ID: &str = "mov_text";
pub const WEBVTT_CODEC_ID: &str = "webvtt";

/// Build a subtitle decoder by dispatching on `params.codec_id`.
pub fn make_decoder(params: &CodecParameters) -> Result<Box<dyn Decoder>> {
    let kind = match (params.codec_id.as_str(), &params.tag) {
        (MOV_TEXT_CODEC_ID, _) => Payload::Tx3g,
        (SRT_CODEC_ID, Some(oxideav_core::CodecTag::Matroska(id))) if id == "S_TEXT/UTF8" => {
            Payload::MatroskaSrt
        }
        (WEBVTT_CODEC_ID, Some(oxideav_core::CodecTag::Matroska(id))) if id == "S_TEXT/WEBVTT" => {
            Payload::MatroskaVtt
        }
        (WEBVTT_CODEC_ID, Some(oxideav_core::CodecTag::Matroska(id)))
            if id.starts_with("D_WEBVTT/") =>
        {
            Payload::WebmVtt
        }
        _ => Payload::Standalone(classify(&params.codec_id)?),
    };
    Ok(Box::new(SubtitleDecoder {
        kind,
        codec_id: params.codec_id.clone(),
        pending: VecDeque::new(),
        eof: false,
    }))
}

/// Build a subtitle encoder by dispatching on `params.codec_id`.
pub fn make_encoder(params: &CodecParameters) -> Result<Box<dyn Encoder>> {
    let kind = classify(&params.codec_id)?;
    let mut p = params.clone();
    p.media_type = MediaType::Subtitle;
    Ok(Box::new(SubtitleEncoder {
        kind,
        params: p,
        pending: VecDeque::new(),
    }))
}

#[derive(Clone, Copy, Debug)]
enum Kind {
    Srt,
    WebVtt,
    EbuStl,
    Sami,
    Ttml,
}

fn classify(id: &CodecId) -> Result<Kind> {
    match id.as_str() {
        SRT_CODEC_ID => Ok(Kind::Srt),
        WEBVTT_CODEC_ID => Ok(Kind::WebVtt),
        ebu_stl::CODEC_ID => Ok(Kind::EbuStl),
        sami::CODEC_ID => Ok(Kind::Sami),
        ttml::CODEC_ID => Ok(Kind::Ttml),
        other => Err(Error::unsupported(format!(
            "not a subtitle codec id: {other}"
        ))),
    }
}

// ---- Decoder -------------------------------------------------------------

enum Payload {
    Standalone(Kind),
    MatroskaSrt,
    MatroskaVtt,
    WebmVtt,
    Tx3g,
}

impl Payload {
    fn decode(&self, data: &[u8]) -> Result<Option<oxideav_core::SubtitleCue>> {
        use crate::encoding::decode_subtitle_text;
        let segments = match self {
            Self::Standalone(kind) => {
                return match kind {
                    Kind::Srt => srt::bytes_to_cue(data),
                    Kind::WebVtt => webvtt::bytes_to_cue(data),
                    Kind::EbuStl => ebu_stl::bytes_to_cue(data),
                    Kind::Sami => sami::bytes_to_cue(data),
                    Kind::Ttml => ttml::bytes_to_cue(data),
                }
                .map(Some);
            }
            Self::MatroskaSrt => srt::parse_inline_tags(&decode_subtitle_text(data)),
            Self::MatroskaVtt => webvtt::parse_vtt_inline(&decode_subtitle_text(data)),
            Self::WebmVtt => {
                // WebM prefixes the body with the identifier and settings,
                // each on its own line even when empty.
                let text = decode_subtitle_text(data);
                let body = text
                    .splitn(3, '\n')
                    .nth(2)
                    .ok_or_else(|| Error::invalid("WebM WebVTT: missing cue header"))?;
                webvtt::parse_vtt_inline(body)
            }
            Self::Tx3g => {
                // QuickTime subtitle sample data. The byte count excludes
                // the length word and any trailing display modifiers.
                let (length, rest) = data
                    .split_first_chunk::<2>()
                    .ok_or_else(|| Error::invalid("tx3g: missing text length"))?;
                let n = usize::from(u16::from_be_bytes(*length));
                if n == 0 {
                    return Ok(None); // clear sample during a gap
                }
                let text = rest
                    .get(..n)
                    .ok_or_else(|| Error::invalid("tx3g: truncated text"))?;
                plain_segments(decode_subtitle_text(text))
            }
        };
        Ok(Some(oxideav_core::SubtitleCue {
            segments,
            ..Default::default()
        }))
    }
}

fn plain_segments(text: String) -> Vec<oxideav_core::Segment> {
    use oxideav_core::Segment;
    if !text.contains('\n') {
        return vec![Segment::Text(text)];
    }
    let mut out = Vec::new();
    for (i, line) in text.split('\n').enumerate() {
        if i != 0 {
            out.push(Segment::LineBreak);
        }
        if !line.is_empty() {
            out.push(Segment::Text(line.to_string()));
        }
    }
    out
}

struct SubtitleDecoder {
    kind: Payload,
    codec_id: CodecId,
    pending: VecDeque<Frame>,
    eof: bool,
}

impl Decoder for SubtitleDecoder {
    fn codec_id(&self) -> &CodecId {
        &self.codec_id
    }

    fn send_packet(&mut self, packet: &Packet) -> Result<()> {
        if let Some(mut cue) = self.kind.decode(&packet.data)? {
            apply_packet_timing(&mut cue, packet);
            self.pending.push_back(Frame::Subtitle(cue));
        }
        Ok(())
    }

    fn receive_frame(&mut self) -> Result<Frame> {
        if let Some(f) = self.pending.pop_front() {
            return Ok(f);
        }
        if self.eof {
            return Err(Error::Eof);
        }
        Err(Error::NeedMore)
    }

    fn flush(&mut self) -> Result<()> {
        self.eof = true;
        Ok(())
    }

    fn reset(&mut self) -> Result<()> {
        // Text subtitle decoder — no DSP state. Drop the pending cue
        // queue and clear the eof flag so post-seek `receive_frame` can
        // report NeedMore rather than Eof before the next packet arrives.
        self.pending.clear();
        self.eof = false;
        Ok(())
    }
}

// ---- Encoder -------------------------------------------------------------

struct SubtitleEncoder {
    kind: Kind,
    params: CodecParameters,
    pending: VecDeque<Packet>,
}

impl Encoder for SubtitleEncoder {
    fn codec_id(&self) -> &CodecId {
        &self.params.codec_id
    }

    fn output_params(&self) -> &CodecParameters {
        &self.params
    }

    fn send_frame(&mut self, frame: &Frame) -> Result<()> {
        let cue = match frame {
            Frame::Subtitle(c) => c,
            _ => return Err(Error::invalid("subtitle encoder: expected Frame::Subtitle")),
        };
        let payload = match self.kind {
            Kind::Srt => srt::cue_to_bytes(cue),
            Kind::WebVtt => webvtt::cue_to_bytes(cue),
            Kind::EbuStl => ebu_stl::cue_to_bytes(cue)?,
            Kind::Sami => sami::cue_to_bytes(cue),
            Kind::Ttml => ttml::cue_to_bytes(cue),
        };
        let tb = TimeBase::new(1, 1_000_000);
        let mut pkt = Packet::new(0, tb, payload);
        pkt.pts = Some(cue.start_us);
        pkt.dts = Some(cue.start_us);
        pkt.duration = Some(cue.end_us.saturating_sub(cue.start_us).max(0));
        pkt.flags.keyframe = true;
        self.pending.push_back(pkt);
        Ok(())
    }

    fn receive_packet(&mut self) -> Result<Packet> {
        self.pending.pop_front().ok_or(Error::NeedMore)
    }

    fn flush(&mut self) -> Result<()> {
        Ok(())
    }
}

/// A muxer or segment timeline may have shifted the packet away from
/// the times embedded in the cue text. Keep the original span if there
/// is no usable packet duration.
pub(crate) fn apply_packet_timing(cue: &mut oxideav_core::SubtitleCue, packet: &Packet) {
    let micros = |t| packet.time_base.rescale_checked(t, TimeBase::MICROS);
    let start = packet.pts.and_then(micros).unwrap_or(cue.start_us);
    let span = packet
        .duration
        .and_then(micros)
        .filter(|d| *d >= 0)
        .unwrap_or_else(|| cue.end_us.saturating_sub(cue.start_us));
    cue.start_us = start;
    cue.end_us = start.saturating_add(span);
}
