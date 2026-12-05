//! CJK-friendly emphasis and GFM-style bare links for `pulldown-cmark` text
//! events.
//!
//! `pulldown-cmark` 0.13.6 does not enable the CJK-friendly emphasis
//! amendment yet. Text such as `**注意：**中文` therefore arrives as one text
//! event containing literal markers. This module re-pairs those markers with
//! the CJK-friendly flanking rules and turns bare URLs into links.

use crate::markdown::{
    emoji,
    heal::{self, EmphasisKind},
};

#[derive(Clone, Debug, PartialEq)]
pub enum InlinePiece {
    Text(String),
    Emphasis(Vec<InlinePiece>),
    Strong(Vec<InlinePiece>),
    Strikethrough(Vec<InlinePiece>),
    Link {
        url: String,
        label: Vec<InlinePiece>,
    },
}

impl InlinePiece {
    #[cfg(test)]
    pub fn plain_text(&self) -> String {
        match self {
            Self::Text(text) => text.clone(),
            Self::Emphasis(children)
            | Self::Strong(children)
            | Self::Strikethrough(children)
            | Self::Link {
                label: children, ..
            } => children.iter().map(Self::plain_text).collect(),
        }
    }
}

/// Processes a single `Text` event: emoji shortcodes, CJK emphasis, then bare
/// links.
pub fn enrich(text: &str) -> Vec<InlinePiece> {
    let text = emoji::replace_shortcodes(text);
    emphasis_pieces(&text)
        .into_iter()
        .flat_map(linkify_piece)
        .collect()
}

fn linkify_piece(piece: InlinePiece) -> Vec<InlinePiece> {
    match piece {
        InlinePiece::Text(text) => linkify(&text),
        InlinePiece::Emphasis(children) => vec![InlinePiece::Emphasis(
            children.into_iter().flat_map(linkify_piece).collect(),
        )],
        InlinePiece::Strong(children) => vec![InlinePiece::Strong(
            children.into_iter().flat_map(linkify_piece).collect(),
        )],
        InlinePiece::Strikethrough(children) => vec![InlinePiece::Strikethrough(
            children.into_iter().flat_map(linkify_piece).collect(),
        )],
        InlinePiece::Link { url, label } => vec![InlinePiece::Link {
            url,
            label: label.into_iter().flat_map(linkify_piece).collect(),
        }],
    }
}

fn push_text(pieces: &mut Vec<InlinePiece>, text: &str) {
    if text.is_empty() {
        return;
    }
    if let Some(InlinePiece::Text(existing)) = pieces.last_mut() {
        existing.push_str(text);
    } else {
        pieces.push(InlinePiece::Text(text.to_owned()));
    }
}

fn emphasis_pieces(text: &str) -> Vec<InlinePiece> {
    let spans = heal::cjk_emphasis_spans(text);
    if spans.is_empty() {
        return vec![InlinePiece::Text(text.to_owned())];
    }

    let mut events: Vec<(usize, u8, usize, EmphasisKind)> = Vec::new();
    let mut skips: Vec<(usize, usize)> = Vec::new();
    for span in &spans {
        events.push((span.open_at, 1, span.depth, span.kind));
        events.push((span.close_at, 0, span.depth, span.kind));
        skips.push((span.open_at.saturating_sub(span.markers), span.open_at));
        skips.push((
            span.close_at,
            (span.close_at + span.markers).min(text.len()),
        ));
    }
    if events
        .iter()
        .any(|(position, _, _, _)| !text.is_char_boundary(*position))
    {
        return vec![InlinePiece::Text(text.to_owned())];
    }
    skips.sort_by_key(|(start, _)| *start);

    let mut stack: Vec<(EmphasisKind, Vec<InlinePiece>)> = Vec::new();
    let mut root: Vec<InlinePiece> = Vec::new();
    let mut event_index = 0usize;
    let mut skip_index = 0usize;
    let mut position = 0usize;
    while position <= text.len() {
        while event_index < events.len() && events[event_index].0 == position {
            let (_, kind, _, emphasis) = events[event_index];
            event_index += 1;
            if kind == 0 {
                let Some((popped_kind, children)) = stack.pop() else {
                    return vec![InlinePiece::Text(text.to_owned())];
                };
                let node = match popped_kind {
                    EmphasisKind::Emphasis => InlinePiece::Emphasis(children),
                    EmphasisKind::Strong => InlinePiece::Strong(children),
                    EmphasisKind::Strikethrough => InlinePiece::Strikethrough(children),
                };
                if let Some((_, parent)) = stack.last_mut() {
                    parent.push(node);
                } else {
                    root.push(node);
                }
            } else {
                stack.push((emphasis, Vec::new()));
            }
        }
        if position >= text.len() {
            break;
        }
        if skip_index < skips.len() && skips[skip_index].0 == position {
            position = skips[skip_index].1.max(position + 1);
            skip_index += 1;
            continue;
        }
        let Some(character) = text[position..].chars().next() else {
            break;
        };
        let next = position + character.len_utf8();
        push_text(
            stack
                .last_mut()
                .map(|(_, children)| children)
                .unwrap_or(&mut root),
            &text[position..next],
        );
        position = next;
    }
    if !stack.is_empty() || event_index != events.len() {
        return vec![InlinePiece::Text(text.to_owned())];
    }
    root
}

const CJK_BOUNDARY: &[char] = &[
    '。', '．', '，', '、', '？', '！', '：', '；', '（', '）', '【', '】', '「', '」', '『', '』',
    '〈', '〉', '《', '》',
];

fn starts_with_ignore_ascii_case(text: &str, prefix: &str) -> bool {
    text.get(..prefix.len())
        .is_some_and(|head| head.eq_ignore_ascii_case(prefix))
}

fn link_start_at(text: &str, index: usize) -> Option<(&'static str, &'static str, bool)> {
    let rest = &text[index..];
    for (prefix, display_prefix, protocol) in [
        ("https://", "https://", true),
        ("http://", "http://", true),
        ("www.", "", false),
        ("mailto:", "mailto:", true),
    ] {
        if starts_with_ignore_ascii_case(rest, prefix) {
            if index > 0 {
                let previous = text[..index].chars().next_back().unwrap_or(' ');
                if protocol {
                    if prefix != "mailto:" && previous.is_ascii_alphanumeric() {
                        return None;
                    }
                } else if !(previous.is_whitespace()
                    || matches!(previous, '(' | '*' | '_' | '[' | ']' | '~' | '"' | '\''))
                {
                    return None;
                }
            }
            return Some((prefix, display_prefix, protocol));
        }
    }
    None
}

fn is_url_tail_punctuation(character: char) -> bool {
    matches!(
        character,
        '.' | ','
            | ';'
            | ':'
            | '!'
            | '?'
            | ')'
            | ']'
            | '}'
            | '"'
            | '\''
            | '…'
            | '。'
            | '，'
            | '；'
            | '：'
            | '！'
            | '？'
            | '）'
            | '】'
            | '」'
            | '』'
            | '〉'
            | '》'
    )
}

fn linkify(text: &str) -> Vec<InlinePiece> {
    let mut pieces = Vec::new();
    let mut copied_to = 0usize;
    let mut index = 0usize;
    while index < text.len() {
        let Some((_prefix, display_prefix, protocol)) = link_start_at(text, index) else {
            index += text[index..].chars().next().map_or(1, char::len_utf8);
            continue;
        };
        let mut end = index + _prefix.len();
        while end < text.len() {
            let character = text[end..].chars().next().unwrap_or('\0');
            if character.is_whitespace()
                || matches!(character, '<' | '>' | '"' | '\'' | '`')
                || CJK_BOUNDARY.contains(&character)
            {
                break;
            }
            end += character.len_utf8();
        }
        while end > index {
            let character = text[..end].chars().next_back().unwrap_or('\0');
            if !is_url_tail_punctuation(character) {
                break;
            }
            // Keep a closing parenthesis that balances one inside the URL.
            if character == ')' {
                let candidate = &text[index..end];
                let opens = candidate.chars().filter(|c| *c == '(').count();
                let closes = candidate.chars().filter(|c| *c == ')').count();
                if opens >= closes {
                    break;
                }
            }
            end -= character.len_utf8();
        }
        if end <= index + _prefix.len() {
            index += _prefix.len();
            continue;
        }
        push_text(&mut pieces, &text[copied_to..index]);
        let label = &text[index..end];
        let url = if protocol {
            label.to_owned()
        } else {
            format!("http://{label}")
        };
        let display = if display_prefix.is_empty() {
            label
        } else {
            &text[index + display_prefix.len()..end]
        };
        pieces.push(InlinePiece::Link {
            url,
            label: vec![InlinePiece::Text(display.to_owned())],
        });
        copied_to = end;
        index = end;
    }
    if copied_to < text.len() {
        push_text(&mut pieces, &text[copied_to..]);
    }
    if pieces.is_empty() {
        vec![InlinePiece::Text(text.to_owned())]
    } else {
        pieces
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cjk_bold_and_italic_are_wrapped() {
        let pieces = enrich("**注意：**中文");
        let strong = pieces
            .iter()
            .find(|piece| matches!(piece, InlinePiece::Strong(_)))
            .expect("strong piece");
        assert_eq!(strong.plain_text(), "注意：");
        assert_eq!(
            pieces.last().map(InlinePiece::plain_text).as_deref(),
            Some("中文")
        );

        let pieces = enrich("中文_斜体_中文");
        let emphasis = pieces
            .iter()
            .find(|piece| matches!(piece, InlinePiece::Emphasis(_)))
            .expect("emphasis piece");
        assert_eq!(emphasis.plain_text(), "斜体");
    }

    #[test]
    fn emoji_runs_before_links() {
        let pieces = enrich(":rocket: https://example.com/a。继续");
        assert_eq!(pieces[0].plain_text(), "🚀 ");
        assert!(
            matches!(&pieces[1], InlinePiece::Link { url, .. } if url == "https://example.com/a")
        );
        assert_eq!(pieces[2].plain_text(), "。继续");
    }

    #[test]
    fn bare_www_and_mailto_links() {
        let pieces = enrich("see www.example.com and mailto:a@b.c");
        let links = pieces
            .iter()
            .filter_map(|piece| match piece {
                InlinePiece::Link { url, .. } => Some(url.as_str()),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert_eq!(links, ["http://www.example.com", "mailto:a@b.c"]);
    }

    #[test]
    fn plain_text_is_untouched() {
        let pieces = enrich("hello world");
        assert_eq!(pieces, vec![InlinePiece::Text("hello world".to_owned())]);
    }

    #[test]
    fn code_and_math_event_pieces_are_not_processed_here() {
        // `enrich` is only called for Text events; inline code arrives as
        // `Event::Code`, so the markers stay literal in normal prose.
        assert_eq!(enrich("`**x**`")[0].plain_text(), "`**x**`");
    }
}
