use super::marked::to_terminal_text;
use super::{App, AwaitedEvent, display_event};
use ratatui::buffer::Buffer;
use ratatui::layout::{Alignment, Constraint, Layout, Rect};
use ratatui::style::Stylize;
use ratatui::text::Text;
use ratatui::widgets::{Block, Borders, Paragraph, StatefulWidget, Widget, Wrap};

impl Widget for &mut App {
    fn render(self, area: Rect, buf: &mut Buffer) {
        let view = self.player.view();
        let has_message = view.is_some_and(|v| v.has_message());
        let has_selectable = view.is_some_and(|v| v.has_available_selectable());
        // A system message has no speaker, but is labeled so that it is told apart from narration.
        let name = view.and_then(|v| {
            v.actor()
                .map(|a| a.name().to_string())
                .or_else(|| v.is_system_message().then(|| "System".to_string()))
        });
        let message = (view.and_then(|v| v.as_message()))
            .map(|m| to_terminal_text(m.marked_text(), m.visible_str().len()));

        // What was selected of each choice that stays under what is shown.
        let path: Vec<&str> = (self.player.layers().iter())
            .filter_map(|layer| Some(layer.item(layer.selected()?)?.text()))
            .collect();
        let path = path.join(" > ");

        let answer_lines = self.answer_lines();
        let [
            path_area,
            name_area,
            dialogue_area,
            answer_area,
            log_area,
            help_area,
        ] = Layout::vertical(
            [
                Constraint::Length(if path.is_empty() { 0 } else { 3 }),
                Constraint::Length(if has_message { 3 } else { 0 }),
                Constraint::Length(5),
                Constraint::Length(answer_lines.as_ref().map_or(0, |l| l.len() as u16 + 2)),
                Constraint::Percentage(100),
                Constraint::Length(3),
            ]
            .as_ref(),
        )
        .areas(area);

        let [message_area, selectable_area] = Layout::horizontal(
            [
                Constraint::Percentage(100),
                Constraint::Min(if has_selectable { 20 } else { 0 }),
            ]
            .as_ref(),
        )
        .areas(dialogue_area);

        self.render_log(log_area, buf);
        self.render_help(help_area, buf);

        if !path.is_empty() {
            App::render_path(path_area, &path, buf);
        }

        if let Some(name) = &name {
            self.render_name(name_area, name, buf);
        }

        if let Some(message) = message {
            self.render_message(message_area, message, buf);
        }

        if has_selectable {
            self.render_selectable(selectable_area, buf);
        }

        if let Some(lines) = answer_lines {
            App::render_answer(answer_area, &lines, buf);
        }

        if let Some(awaited) = &self.awaited {
            App::render_awaited(message_area, awaited, buf);
        }
    }
}

impl App {
    fn render_name(&self, area: Rect, name: &str, buf: &mut Buffer) {
        let block = Block::new()
            .borders(Borders::ALL)
            .title_alignment(Alignment::Left)
            .title("Name");
        let paragraph = Paragraph::new(name).wrap(Wrap { trim: true });
        Widget::render(paragraph.block(block), area, buf);
    }

    fn render_path(area: Rect, path: &str, buf: &mut Buffer) {
        let block = Block::new()
            .borders(Borders::ALL)
            .title_alignment(Alignment::Left)
            .title("Open choices");
        Widget::render(Paragraph::new(path).block(block), area, buf);
    }

    fn render_message(&self, area: Rect, message: Text<'_>, buf: &mut Buffer) {
        let block = Block::new()
            .borders(Borders::ALL)
            .title_alignment(Alignment::Left)
            .title("Message");
        let paragraph = Paragraph::new(message).wrap(Wrap { trim: true });
        Widget::render(paragraph.block(block), area, buf);
    }

    /// What is shown of the answer being typed, line by line. `None` when there is none.
    fn answer_lines(&self) -> Option<Vec<String>> {
        let answer = self.answer.as_ref()?;
        let input = self.player.view()?.as_input()?;
        let mut lines = vec![format!("{answer}_")];
        if let Some(refusal) = input.refusal() {
            lines.push(format!("Refused: {refusal}"));
        }
        if let Some(hint) = input.hint() {
            lines.push(format!("Hint: {hint}"));
        }
        if !input.suggestions().is_empty() {
            let suggestions = input.suggestions().join(", ");
            lines.push(format!("Suggestions (Up/Down): {suggestions}"));
        }
        Some(lines)
    }

    fn render_answer(area: Rect, lines: &[String], buf: &mut Buffer) {
        let block = Block::new()
            .borders(Borders::ALL)
            .title_alignment(Alignment::Left)
            .title("Answer");
        Widget::render(Paragraph::new(lines.join("\n")).block(block), area, buf);
    }

    fn render_awaited(area: Rect, awaited: &AwaitedEvent, buf: &mut Buffer) {
        let block = Block::new()
            .borders(Borders::ALL)
            .title_alignment(Alignment::Left)
            .title("Waiting for an event");
        let event = display_event(&awaited.event);
        let text = match &awaited.event.result {
            Some(ty) => format!("{event}\nResult ({ty}): {}_", awaited.result),
            None => format!("{event}\nPress Enter to complete it"),
        };
        let paragraph = Paragraph::new(text).wrap(Wrap { trim: true });
        Widget::render(paragraph.block(block), area, buf);
    }

    fn render_selectable(&mut self, area: Rect, buf: &mut Buffer) {
        use ratatui::style::{Color, Modifier, Style};
        use ratatui::widgets::{List, ListItem};
        const DISABLED_STYLE: Style = Style::new().fg(Color::DarkGray);
        const SELECTED_STYLE: Style = Style::new().bg(Color::White).add_modifier(Modifier::BOLD);

        let block = Block::new()
            .borders(Borders::ALL)
            .title_alignment(Alignment::Left)
            .title("Choice/Confirm");

        match self.player.selectable_list() {
            None => Widget::render(block, area, buf),
            Some(selectable_list) => {
                let items = selectable_list
                    .marked_texts()
                    .into_iter()
                    .enumerate()
                    .map(|(index, text)| {
                        let item = ListItem::new(to_terminal_text(text, text.text().len()));
                        if selectable_list.is_enabled(index) {
                            item
                        } else {
                            item.style(DISABLED_STYLE)
                        }
                    })
                    .collect::<Vec<_>>();

                self.list_state.select(selectable_list.selected());
                let list = List::new(items).highlight_style(SELECTED_STYLE);
                StatefulWidget::render(list.block(block), area, buf, &mut self.list_state)
            }
        };
    }

    fn render_log(&mut self, area: Rect, buf: &mut Buffer) {
        use ratatui::style::{Color, Style};
        use ratatui::text::{Line, Span};

        let logs = self.log_collector.get_logs();
        let log_count = logs.len();
        if self.prev_log_count != log_count {
            self.prev_log_count = log_count;
            self.update_log_scroll();
        }

        let content_height = area.height.saturating_sub(2) as usize;

        let start_idx = if self.log_auto_scroll && log_count > content_height {
            log_count - content_height
        } else if self.log_scroll_offset + content_height >= log_count {
            log_count.saturating_sub(content_height)
        } else {
            self.log_scroll_offset
        };
        let end_idx = (start_idx + content_height).min(log_count);

        let log_lines = logs[start_idx..end_idx]
            .iter()
            .rev()
            .map(|entry| {
                use tracing::Level;
                let level_style = match entry.level {
                    Level::ERROR => Style::default().fg(Color::Red),
                    Level::WARN => Style::default().fg(Color::Yellow),
                    Level::INFO => Style::default().fg(Color::Blue),
                    Level::DEBUG => Style::default().fg(Color::Green),
                    Level::TRACE => Style::default().fg(Color::Magenta),
                };
                Line::from(vec![
                    Span::styled(format!("[{}] ", entry.level), level_style),
                    Span::raw(format!(
                        "{}: {}",
                        entry.timestamp.strftime("%H:%M:%S%.3f"),
                        entry.message
                    )),
                ])
            })
            .collect::<Vec<_>>();

        let text = Text::from(log_lines);

        let title = if self.log_auto_scroll {
            format!("Log Output ({}/{}) [Auto]", end_idx, log_count)
        } else {
            format!(
                "Log Output ({}/{}) [Manual - Line {}]",
                end_idx,
                log_count,
                start_idx + 1
            )
        };

        let block = Block::new()
            .borders(Borders::ALL)
            .title_alignment(Alignment::Left)
            .title(title);

        let paragraph = Paragraph::new(text).wrap(Wrap { trim: true });

        Widget::render(paragraph.block(block), area, buf);
    }

    fn render_help(&self, area: Rect, buf: &mut Buffer) {
        let block = Block::new()
            .borders(Borders::ALL)
            .title_alignment(Alignment::Left)
            .title("Help");
        let typing_result = |awaited: &AwaitedEvent| awaited.event.result.is_some();
        let text = if !self.paused && self.awaited.as_ref().is_some_and(typing_result) {
            "Esc: quit | Enter: complete the event with the result (JSON, or as it is for a string) | Backspace: delete"
        } else if self.answer.is_some() {
            "Esc: quit | Enter: submit the answer | Backspace: delete | Up/Down: pick a suggestion"
        } else {
            "q/Esc: quit | Enter: advance/confirm | Up/Down: select | Tab: skip | Backspace: back | f: fast-forward | p: pause/resume | r: restart"
        };
        let text = text.dark_gray();
        let paragraph = Paragraph::new(text).wrap(Wrap { trim: true });

        Widget::render(paragraph.block(block), area, buf);
    }
}
