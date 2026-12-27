use diavolo_player::{MarkedText, SpanKind};
use ratatui::style::Stylize;
use ratatui::text::{Line, Span, Text};

/// The first `visible` bytes of `marked` as shown in a terminal: emphasis in bold, and a
/// reading in parentheses after the words it is of, once all of them are shown.
pub(super) fn to_terminal_text(marked: &MarkedText, visible: usize) -> Text<'static> {
    let shown = &marked.text()[..visible];
    // Everywhere the text may look different, or a reading may follow.
    let mut ends: Vec<usize> = (marked.spans().iter())
        .flat_map(|span| [span.range.start, span.range.end])
        .filter(|&index| index < visible)
        .chain([visible])
        .collect();
    ends.sort_unstable();
    ends.dedup();

    let mut lines = vec![Line::default()];
    let mut start = 0;
    for end in ends {
        let is_emphasized = (marked.spans().iter()).any(|span| {
            matches!(span.kind, SpanKind::Emphasis { .. })
                && span.range.start <= start
                && end <= span.range.end
        });
        for (index, part) in shown[start..end].split('\n').enumerate() {
            if index > 0 {
                lines.push(Line::default());
            }
            if !part.is_empty() {
                let part = Span::raw(part.to_owned());
                push(&mut lines, if is_emphasized { part.bold() } else { part });
            }
        }
        for span in marked.spans().iter().filter(|span| span.range.end == end) {
            if let SpanKind::Ruby { reading } = &span.kind {
                push(&mut lines, Span::raw(format!("({reading})")).dim());
            }
        }
        start = end;
    }
    Text::from(lines)
}

fn push(lines: &mut [Line<'static>], span: Span<'static>) {
    lines
        .last_mut()
        .expect("there is always a line")
        .push_span(span);
}

#[cfg(test)]
mod tests {
    use super::*;
    use diavolo_player::{Input, Player, RawDialogueData};
    use std::time::Duration;

    #[test]
    fn tags_are_shown() {
        let (mut player, _session) = Player::new();
        let yaml = "nodes:\n  main:\n  - message: \"a<em>b\\n<ruby reading=C>c</ruby></em>d\"\n";
        player.play(RawDialogueData::new(yaml)).unwrap();
        player.dispatch(Input::Tick(Duration::ZERO));
        let view = player.view().unwrap();
        let marked = view.as_message().unwrap().marked_text();

        let shown = |visible| to_terminal_text(marked, visible);
        assert_eq!(
            shown(marked.text().len()),
            Text::from(vec![
                Line::from(vec!["a".into(), "b".bold()]),
                Line::from(vec!["c".bold(), "(C)".dim(), "d".into()]),
            ])
        );
        // The reading is not shown before the words.
        assert_eq!(
            shown(3),
            Text::from(vec![
                Line::from(vec!["a".into(), "b".bold()]),
                Line::default()
            ])
        );
        assert_eq!(shown(0), Text::from(Line::default()));
    }
}
