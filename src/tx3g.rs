//! QuickTime subtitle sample data and `styl` records (QTFF, Subtitle Media).
use crate::encoding::{decode_text_lossy, normalize_newlines};
use oxideav_core::{Error, Result, Segment, SubtitleCue};

#[derive(Clone, Copy, Default)]
pub(crate) struct Style {
    face: u8,
    color: Option<(u8, u8, u8)>,
}

impl Style {
    pub fn from_entry(entry: &[u8]) -> Self {
        // Display flags, justification, background and default text box
        // precede the 12-byte default style record.
        entry.get(18..30).map(Self::record).unwrap_or_default()
    }

    fn record(record: &[u8]) -> Self {
        let rgb = (record[8], record[9], record[10]);
        Self {
            face: record[6],
            color: (record[11] != 0 && rgb != (255, 255, 255)).then_some(rgb),
        }
    }

    fn append(self, out: &mut Vec<Segment>, part: String) {
        if part.is_empty() {
            return;
        }
        let mut run = plain_segments(normalize_newlines(part));
        if self.face & 4 != 0 {
            run = vec![Segment::Underline(run)];
        }
        if self.face & 2 != 0 {
            run = vec![Segment::Italic(run)];
        }
        if self.face & 1 != 0 {
            run = vec![Segment::Bold(run)];
        }
        if let Some(rgb) = self.color {
            out.push(Segment::Color { rgb, children: run });
        } else {
            out.extend(run);
        }
    }

    pub fn decode(self, data: &[u8]) -> Result<Option<SubtitleCue>> {
        let (length, rest) = data
            .split_first_chunk::<2>()
            .ok_or_else(|| Error::invalid("tx3g: missing text length"))?;
        let n = usize::from(u16::from_be_bytes(*length));
        if n == 0 {
            return Ok(None);
        }
        let (bytes, extensions) = rest
            .split_at_checked(n)
            .ok_or_else(|| Error::invalid("tx3g: truncated text"))?;
        let text = decode_text_lossy(bytes);
        let mut segments = Vec::new();
        if let Some(records) = styles(extensions) {
            // Character offsets refer to the decoded text before newline
            // normalization. Walk the text once, ignoring invalid or
            // overlapping ranges so no substring can be emitted twice.
            let mut chars = text.chars();
            let mut pos = 0;
            for record in records.as_chunks::<12>().0 {
                let start = usize::from(u16::from_be_bytes([record[0], record[1]]));
                let end = usize::from(u16::from_be_bytes([record[2], record[3]]));
                if start < pos || end <= start {
                    continue;
                }
                self.append(&mut segments, chars.by_ref().take(start - pos).collect());
                Self::record(record)
                    .append(&mut segments, chars.by_ref().take(end - start).collect());
                pos = end;
            }
            self.append(&mut segments, chars.collect());
        } else {
            self.append(&mut segments, text);
        }
        Ok(Some(SubtitleCue {
            segments,
            ..Default::default()
        }))
    }
}

// A broken optional atom must not discard a readable caption.
fn styles(mut tail: &[u8]) -> Option<&[u8]> {
    while let Some((head, rest)) = tail.split_first_chunk::<8>() {
        let size = u32::from_be_bytes(head[..4].try_into().ok()?) as usize;
        let (body, next) = rest.split_at_checked(size.checked_sub(8)?)?;
        if &head[4..] == b"styl" {
            let (count, records) = body.split_first_chunk::<2>()?;
            let len = usize::from(u16::from_be_bytes(*count)) * 12;
            return records.get(..len);
        }
        tail = next;
    }
    None
}

fn plain_segments(text: String) -> Vec<Segment> {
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
