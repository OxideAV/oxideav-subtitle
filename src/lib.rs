//! Standalone-subtitle codecs + containers for oxideav.
//!
//! Hosts the lightweight text subtitle formats, their cross-format
//! converters, and a text-to-RGBA rendering stack (bitmap font +
//! compositor + `RenderedSubtitleDecoder` wrapper).
//!
//! The ASS / SSA **text-side** pipeline lives here (`ass_script` whole-file
//! parse / write, `ass_style_row`, `ass_event`, `ass_resolve` override-tag
//! style resolution, `ass_emit`, `ass_tags` tokenizer, `ass_script_info`).
//! Advanced **rendering** (animated tags, sub-pixel positioning, karaoke
//! playback) lives in the sibling `oxideav-ass` crate. Bitmap-native
//! subtitle formats (PGS, DVB, VobSub) live in `oxideav-sub-image`.
//!
//! | Format        | Codec id      | Container name | Extensions       |
//! |---------------|---------------|----------------|------------------|
//! | SubRip        | `subrip`      | `srt`          | `.srt`           |
//! | WebVTT        | `webvtt`      | `webvtt`       | `.vtt`           |
//! | MicroDVD      | `microdvd`    | `microdvd`     | `.sub`, `.txt`   |
//! | MPL2          | `mpl2`        | `mpl2`         | `.mpl`           |
//! | MPsub         | `mpsub`       | `mpsub`        | `.sub`           |
//! | VPlayer       | `vplayer`     | `vplayer`      | `.txt`, `.vpl`   |
//! | PJS           | `pjs`         | `pjs`          | `.pjs`           |
//! | AQTitle       | `aqtitle`     | `aqtitle`      | `.aqt`           |
//! | JACOsub       | `jacosub`     | `jacosub`      | `.jss`, `.js`    |
//! | RealText      | `realtext`    | `realtext`     | `.rt`            |
//! | SubViewer 1   | `subviewer1`  | `subviewer1`   | `.sub`           |
//! | SubViewer 2   | `subviewer2`  | `subviewer2`   | `.sub`           |
//! | TTML          | `ttml`        | `ttml`         | `.ttml`, `.dfxp`, `.xml` |
//! | SAMI          | `sami`        | `sami`         | `.smi`, `.sami`  |
//! | EBU STL       | `ebu_stl`     | `ebu_stl`      | `.stl`           |
//!
//! Shared-extension conflicts (several formats use `.sub` / `.txt`) are
//! resolved content-first: every container ships a probe that scores the
//! first few KB of input and the registry picks the highest-scoring match.
//!
//! ## Cross-format conversion
//!
//! * [`transform::srt_to_webvtt`]
//! * [`transform::webvtt_to_srt`]
//!
//! Converters touching ASS live in the `oxideav-ass` crate.
//!
//! ## Text → RGBA rendering
//!
//! Any subtitle decoder that produces `Frame::Subtitle` can be wrapped in
//! a [`RenderedSubtitleDecoder`] that produces `Frame::Video(Rgba)` at a
//! caller-specified canvas size. Cue dedup means the wrapper emits at most
//! one frame per visible-state change.
//!
//! In-container subtitle tracks (MKV / MP4 sub streams) are out of scope —
//! this crate deals with standalone files only.

pub mod aqtitle;
pub mod ass_anim;
pub mod ass_emit;
pub mod ass_event;
pub mod ass_resolve;
pub mod ass_script;
pub mod ass_script_info;
pub mod ass_style_row;
pub mod ass_tags;
pub mod codec;
pub mod compositor;
pub mod container;
pub mod ebu_stl;
pub(crate) mod encoding;
pub mod font;
pub mod ir;
pub mod jacosub;
pub mod microdvd;
pub mod mpl2;
pub mod mpsub;
pub mod pjs;
pub mod realtext;
pub mod render;
pub mod sami;
pub mod srt;
pub mod subviewer1;
pub mod subviewer2;
pub(crate) mod timecalc;
pub mod transform;
pub mod ttml;
mod tx3g;
pub mod vplayer;
pub mod webvtt;

use oxideav_core::ContainerRegistry;
use oxideav_core::RuntimeContext;
use oxideav_core::{CodecCapabilities, CodecId, MediaType};
use oxideav_core::{CodecInfo, CodecRegistry};

pub use ass_anim::{
    EvaluatedLine, EvaluatedSpan, FadeAlpha, KaraokeSyllable, animate_style_at, collect_transforms,
    evaluate_line_at, fade_alpha_at, karaoke_fills, position_at, transform_factor,
};
pub use ass_emit::{color_to_string, serialize_line, style_row_to_string};
pub use ass_event::{
    AssEvent, CentiSec, DEFAULT_EVENT_FORMAT, event_to_string, fmt_time, parse_event, parse_time,
};
pub use ass_resolve::{
    ClipRegion, LineLayout, Move, ResolvedLine, ResolvedSpan, ResolvedStyle, Rgba, StyleBase,
    resolve_line, resolve_tokens, resolve_tokens_with_styles,
};
pub use ass_script::{parse as parse_ass, segments_to_ass_text, write as write_ass};
pub use ass_script_info::{AssScriptInfo, Collisions, WrapStyle, script_info, script_info_keys};
pub use ass_style_row::{DEFAULT_V4PLUS_FORMAT, parse_color, parse_format, parse_style_row};
pub use ass_tags::{
    AssBlurKind, AssBorderAxis, AssClipShape, AssColorTarget, AssFadeSpec, AssKaraokeKind,
    AssRotationAxis, AssTag, AssToken, DrawCmd,
};
pub use compositor::Compositor;
pub use font::BitmapFont;
pub use ir::{SourceFormat, SubtitleTrack};
#[cfg(feature = "text")]
pub use render::make_rendered_decoder_with_face;
pub use render::{RenderedSubtitleDecoder, make_rendered_decoder};
pub use transform::{srt_to_webvtt, webvtt_to_srt};
pub use ttml::{
    cue_effective_style, effective_style_for_cue_index, region_style, resolve_referenced_style,
};

/// Shared defaults for standalone text formats.
fn subtitle_caps(impl_name: &str) -> CodecCapabilities {
    // Constructor + builders: `CodecCapabilities` is `#[non_exhaustive]`, so
    // a literal (or struct update) here would stop compiling whenever core
    // adds a field.
    let mut caps = CodecCapabilities::audio(impl_name)
        .with_intra_only(true)
        .with_lossless(true);
    caps.media_type = MediaType::Subtitle;
    caps
}

/// Register all text subtitle codecs (decoders + encoders). Each
/// format's `make_decoder` / `make_encoder` lives in its own module and
/// is registered independently — no dispatch branch to maintain here.
pub fn register_codecs(reg: &mut CodecRegistry) {
    // SRT + WebVTT share codec.rs's dispatcher (legacy).
    for (id, impl_name) in [
        (codec::SRT_CODEC_ID, "subrip_sw"),
        (codec::WEBVTT_CODEC_ID, "webvtt_sw"),
    ] {
        reg.register(
            CodecInfo::new(CodecId::new(id))
                .capabilities(subtitle_caps(impl_name))
                .decoder(codec::make_decoder)
                .encoder(codec::make_encoder),
        );
    }

    reg.register(
        CodecInfo::new(CodecId::new(codec::MOV_TEXT_CODEC_ID))
            .capabilities(
                CodecCapabilities::subtitle("mov_text_sw")
                    .with_lossless(false)
                    .with_decode(),
            )
            .decoder(codec::make_decoder),
    );

    // Per-format factories for the rest.
    macro_rules! register_text {
        ($module:ident, $impl_name:literal) => {
            reg.register(
                CodecInfo::new(CodecId::new($module::CODEC_ID))
                    .capabilities(subtitle_caps($impl_name))
                    .decoder($module::make_decoder)
                    .encoder($module::make_encoder),
            );
        };
    }
    register_text!(microdvd, "microdvd_sw");
    register_text!(mpl2, "mpl2_sw");
    register_text!(mpsub, "mpsub_sw");
    register_text!(vplayer, "vplayer_sw");
    register_text!(pjs, "pjs_sw");
    register_text!(aqtitle, "aqtitle_sw");
    register_text!(jacosub, "jacosub_sw");
    register_text!(realtext, "realtext_sw");
    register_text!(subviewer1, "subviewer1_sw");
    register_text!(subviewer2, "subviewer2_sw");
    register_text!(ttml, "ttml_sw");
    register_text!(sami, "sami_sw");
    register_text!(ebu_stl, "ebu_stl_sw");
}

/// Register the text subtitle containers (demuxers + muxers + probes).
pub fn register_containers(reg: &mut ContainerRegistry) {
    container::register(reg);
}

/// Unified registration entry point — installs all text subtitle
/// codecs into the codec sub-registry and the matching containers
/// into the container sub-registry of the supplied [`RuntimeContext`].
///
/// Also wired into `oxideav_meta::register_all` via the
/// [`oxideav_core::register!`] macro below.
pub fn register(ctx: &mut RuntimeContext) {
    register_codecs(&mut ctx.codecs);
    register_containers(&mut ctx.containers);
}

oxideav_core::register!("subtitle", register);

#[cfg(test)]
mod register_tests {
    use super::*;

    #[test]
    fn register_via_runtime_context_installs_both_sides() {
        let mut ctx = RuntimeContext::new();
        register(&mut ctx);
        let id = CodecId::new(codec::SRT_CODEC_ID);
        assert!(
            ctx.codecs.has_decoder(&id),
            "SRT decoder factory not installed via RuntimeContext"
        );
        assert!(
            ctx.codecs.has_encoder(&id),
            "SRT encoder factory not installed via RuntimeContext"
        );
        assert_eq!(
            ctx.containers.container_for_extension("srt"),
            Some("srt"),
            "SRT container extension not installed via RuntimeContext"
        );
    }
}
