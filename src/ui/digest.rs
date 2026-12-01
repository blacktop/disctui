use ratatui::Frame;
use ratatui::layout::{Constraint, Layout, Rect};
use ratatui::text::{Line, Span};
use ratatui::widgets::{
    Block, List, ListItem, ListState, Padding, Paragraph, Scrollbar, ScrollbarOrientation,
    ScrollbarState, Wrap,
};
use unicode_width::UnicodeWidthStr;

use crate::action::PaneRow;
use crate::app::{App, DigestPaneState, ScopedDigest};
use crate::digest::{self, DigestReport, DigestRow, DigestSection, DigestStage};
use crate::model::LoadScope;
use crate::ui::{MouseTargets, theme, truncate_name};

pub fn render_view(frame: &mut Frame, area: Rect, app: &mut App) {
    if let Some(state) = &mut app.scoped_digest {
        render_scoped(frame, reading_column(area), state);
    }
}

pub fn render_loading(frame: &mut Frame, area: Rect, app: &App) {
    const SPINNER: [&str; 10] = ["⠋", "⠙", "⠹", "⠸", "⠼", "⠴", "⠦", "⠧", "⠇", "⠏"];
    if area.is_empty() {
        return;
    }
    let spinner = SPINNER
        .get(frame.count() % SPINNER.len())
        .copied()
        .unwrap_or("•");
    let (phase, detail, model) = loading_status(app);
    let scope = app
        .scoped_digest
        .as_ref()
        .map_or_else(|| "Daily digest".to_string(), |scope| scope.target.label());
    let window = digest::window_label(digest::DEFAULT_WINDOW);
    let width = usize::from(area.width);
    let mut lines = vec![
        Line::from(vec![
            Span::styled(format!("{spinner}  "), theme::title()),
            Span::styled(
                truncate_name(phase, width.saturating_sub(3)),
                theme::unread_name(),
            ),
        ]),
        Line::styled(
            truncate_name(
                &format!("{} · {window}", digest::terminal_field(&scope)),
                width,
            ),
            theme::dim(),
        ),
    ];
    if let Some(detail) = detail
        && detail != scope
        && app
            .scoped_digest
            .as_ref()
            .is_none_or(|scope| scope.target.channel.is_none())
    {
        lines.push(Line::raw(truncate_name(
            &digest::terminal_field(detail),
            width,
        )));
    }
    if let Some(model) = model {
        lines.push(Line::styled(
            truncate_name(&digest::terminal_field(&model), width),
            theme::dim(),
        ));
    }
    if let Some(progress) = app
        .active_digest()
        .progress
        .as_ref()
        .filter(|progress| progress.total > 0)
    {
        let completed = progress.completed.min(progress.total);
        let track = width.saturating_sub(2).min(26);
        let filled = completed
            .saturating_mul(track)
            .checked_div(progress.total)
            .unwrap_or_default();
        if area.height >= 9 && track > 0 {
            lines.push(Line::default());
            lines.push(Line::from(vec![
                Span::styled("━".repeat(filled), theme::count()),
                Span::styled("─".repeat(track.saturating_sub(filled)), theme::divider()),
            ]));
        }
        lines.push(Line::styled(
            truncate_name(
                &format!(
                    "{completed} of {} processed",
                    digest::plural(progress.total, "channel")
                ),
                width,
            ),
            theme::dim(),
        ));
    }
    let height = u16::try_from(lines.len())
        .unwrap_or(u16::MAX)
        .min(area.height);
    let centered = Rect::new(
        area.x,
        area.y
            .saturating_add(area.height.saturating_sub(height) / 2),
        area.width,
        height,
    );
    frame.render_widget(Paragraph::new(lines).centered(), centered);
}

fn loading_status(app: &App) -> (&'static str, Option<&str>, Option<String>) {
    let state = app.active_digest();
    match state.progress.as_ref().map(|progress| &progress.stage) {
        Some(DigestStage::Reading(channel)) => ("Reading channel history", Some(channel), None),
        Some(DigestStage::Summarizing {
            channel,
            messages,
            model,
        }) => (
            "Summarizing with AI",
            Some(channel),
            Some(format!(
                "{} · {model}",
                digest::plural(*messages, "message")
            )),
        ),
        Some(DigestStage::Assembling) => ("Assembling the digest", None, None),
        None => match &state.waiting_for_channels {
            Some(LoadScope::GuildBootstrap) => ("Waiting for Discord", None, None),
            Some(LoadScope::ChannelList(id)) => (
                "Loading server channels",
                app.guilds
                    .iter()
                    .find(|guild| &guild.id == id)
                    .map(|guild| guild.name.as_str()),
                None,
            ),
            _ => ("Reading channel history", None, None),
        },
    }
}

fn reading_column(area: Rect) -> Rect {
    let width = area
        .width
        .saturating_sub(if area.width > 36 { 4 } else { 2 })
        .min(76);
    let top = (area.height.saturating_sub(20) / 6).min(8);
    Rect::new(
        area.x.saturating_add(area.width.saturating_sub(width) / 2),
        area.y.saturating_add(top),
        width,
        area.height.saturating_sub(top),
    )
}

fn render_scoped(frame: &mut Frame, area: Rect, state: &mut ScopedDigest) {
    if area.is_empty() {
        return;
    }
    let [heading, body] = Layout::vertical([
        Constraint::Length(if area.height >= 12 { 4 } else { 2 }),
        Constraint::Fill(1),
    ])
    .areas(area);
    let report = state.pane.report.as_ref();
    let name = state.target.channel.as_ref().map_or_else(
        || state.target.guild.name.clone(),
        |channel| format!("{}{}", channel.kind.marker(), channel.name),
    );
    let model = report.and_then(|report| report.model.as_deref());
    let window = report.map_or_else(
        || digest::window_label(digest::DEFAULT_WINDOW),
        |report| report.window.clone(),
    );
    let mut meta = if state.target.channel.is_some() {
        format!(
            "{}  ·  {window}",
            digest::terminal_field(&state.target.guild.name)
        )
    } else {
        window
    };
    if let Some(report) = report {
        let count = report.servers.iter().map(|server| server.messages).sum();
        meta.push_str("  ·  ");
        meta.push_str(&digest::plural(count, "message"));
    }
    let width = usize::from(area.width);
    frame.render_widget(
        Paragraph::new(vec![
            Line::styled(
                truncate_name(&digest::terminal_field(&name), width),
                theme::unread_name(),
            ),
            Line::styled(truncate_name(&meta, width), theme::dim()),
        ]),
        heading,
    );

    let Some(report) = report else {
        let text = state
            .error
            .as_deref()
            .unwrap_or_else(|| pending_text(&state.pane));
        let style = if state.error.is_some() {
            theme::error()
        } else {
            theme::dim()
        };
        frame.render_widget(
            Paragraph::new(digest::terminal_field(text))
                .style(style)
                .wrap(Wrap { trim: true }),
            body,
        );
        return;
    };
    let brief = brief_lines(state, body.width);
    let brief_height = u16::try_from(brief.len())
        .unwrap_or(u16::MAX)
        .min(body.height.saturating_sub(4));
    let model_height = u16::from(model.is_some() && body.height >= brief_height.saturating_add(12));
    let [brief_area, report_area, model_area] = Layout::vertical([
        Constraint::Length(brief_height),
        Constraint::Fill(1),
        Constraint::Length(model_height),
    ])
    .areas(body);
    frame.render_widget(Paragraph::new(brief), brief_area);
    render_scoped_report(
        frame,
        report_area,
        report,
        &mut state.pane.list,
        state.target.channel.is_some(),
    );
    if let Some(model) = model {
        let text = format!("Model · {}", digest::terminal_field(model));
        frame.render_widget(
            Paragraph::new(truncate_name(&text, width)).style(theme::dim()),
            model_area,
        );
    }
}

fn brief_lines(state: &ScopedDigest, width: u16) -> Vec<Line<'static>> {
    let mut lines = Vec::new();
    if let Some(brief) = &state.brief {
        let mut points = brief.display_lines().peekable();
        if points.peek().is_some() {
            lines.push(Line::styled("Brief", theme::title()));
            for point in points {
                let width = usize::from(width.saturating_sub(2).max(1));
                for (index, part) in textwrap::wrap(point, width).into_iter().enumerate() {
                    let prefix = if index == 0 { "• " } else { "  " };
                    lines.push(Line::from(vec![
                        Span::styled(prefix, theme::dim()),
                        Span::raw(part.into_owned()),
                    ]));
                }
            }
        }
    }
    if let Some(error) = &state.error {
        lines.extend(
            textwrap::wrap(&digest::terminal_field(error), usize::from(width.max(1)))
                .into_iter()
                .map(|line| Line::styled(line.into_owned(), theme::error())),
        );
    }
    if !lines.is_empty() {
        lines.push(Line::default());
    }
    lines
}

fn render_scoped_report(
    frame: &mut Frame,
    area: Rect,
    report: &DigestReport,
    state: &mut ratatui::widgets::ListState,
    single_channel: bool,
) {
    let rows = report.rows().count();
    let [index, detail] = Layout::vertical([
        Constraint::Length(if rows > 1 && area.height >= 7 {
            u16::try_from(rows)
                .unwrap_or(u16::MAX)
                .saturating_add(2)
                .min(area.height / 2)
                .min(9)
        } else {
            0
        }),
        Constraint::Fill(1),
    ])
    .areas(area);
    if !index.is_empty() {
        let width = usize::from(index.width.saturating_sub(2));
        let items = report.rows().map(|row| {
            let label = match row {
                DigestRow::NeedsYou(item) => format!(
                    "{} · {} · {}",
                    if item.mention { "Mention" } else { "Reply" },
                    item.channel,
                    item.snippet
                ),
                DigestRow::Channel { channel, .. } => format!(
                    "{} · {}",
                    channel.name,
                    digest::plural(channel.messages, "message")
                ),
                DigestRow::Quiet(_) => "Quiet servers".to_string(),
            };
            ListItem::new(truncate_name(&digest::terminal_field(&label), width))
        });
        let list = List::new(items)
            .block(
                Block::new()
                    .title(Line::styled("Report items", theme::title()))
                    .padding(Padding::bottom(1)),
            )
            .highlight_symbol("› ")
            .highlight_style(theme::selected_item());
        frame.render_stateful_widget(list, index, state);
    }
    let Some(row) = report.rows().nth(state.selected().unwrap_or_default()) else {
        return;
    };
    let (title, lines) = match row {
        DigestRow::Channel { channel, .. } if single_channel => (
            "Summary",
            vec![Line::raw(digest::terminal_field(
                channel
                    .summary
                    .as_deref()
                    .or(channel.error.as_deref())
                    .unwrap_or("No AI summary available"),
            ))],
        ),
        DigestRow::Quiet(_) if single_channel => return,
        _ => ("Details", details(row)),
    };
    frame.render_widget(
        Paragraph::new(lines).wrap(Wrap { trim: true }).block(
            Block::new()
                .title(Line::styled(title, theme::title()))
                .padding(Padding::top(1)),
        ),
        detail,
    );
}

fn pending_text(state: &DigestPaneState) -> &'static str {
    if state.waiting_for_channels.is_some() {
        "Loading server channels…"
    } else if state.job.is_some() {
        "Reading channel history…"
    } else {
        "Press S to generate a digest."
    }
}

pub(super) fn render_daily(
    frame: &mut Frame,
    body: Rect,
    state: &mut DigestPaneState,
    targets: &mut MouseTargets,
) {
    let width = body.width.saturating_sub(4).min(100);
    let top = u16::from(body.height >= 26);
    let area = Rect::new(
        body.x.saturating_add(body.width.saturating_sub(width) / 2),
        body.y.saturating_add(top),
        width,
        body.height.saturating_sub(top),
    );
    let Some(report) = &state.report else {
        frame.render_widget(
            Paragraph::new(pending_text(state)).style(theme::dim()),
            area,
        );
        return;
    };
    let footer_height = u16::from(area.height >= 14 && report.model.is_some());
    let [heading, tabs, content, footer] = Layout::vertical([
        Constraint::Length(3),
        Constraint::Length(2),
        Constraint::Fill(1),
        Constraint::Length(footer_height),
    ])
    .areas(area);
    let width = usize::from(width);
    let metadata = format!(
        "{} · {} · {}",
        report.window,
        digest::plural(report.channel_count(), "channel"),
        digest::plural(report.servers.len(), "active server"),
    );
    frame.render_widget(
        Paragraph::new(vec![
            Line::styled("Daily digest", theme::unread_name()),
            Line::styled(truncate_name(&metadata, width), theme::dim()),
        ]),
        heading,
    );

    let selected = state.list.selected().unwrap_or_default();
    let sections: Vec<_> = report.sections().collect();
    let Some((section, range)) = sections.iter().find(|(_, range)| range.contains(&selected))
    else {
        frame.render_widget(
            Paragraph::new("Nothing new in this window.").style(theme::dim()),
            content,
        );
        return;
    };
    render_sections(
        frame,
        tabs,
        &sections,
        selected,
        report.quiet.len(),
        targets,
    );
    let list_height = if range.len() > 1 {
        u16::try_from(range.len())
            .unwrap_or(u16::MAX)
            .saturating_mul(2)
            .min(content.height / 3)
            .min(18)
    } else {
        0
    };
    let [list, _, detail] = Layout::vertical([
        Constraint::Length(list_height),
        Constraint::Length(u16::from(list_height > 0)),
        Constraint::Fill(1),
    ])
    .areas(content);
    render_daily_index(frame, list, report, &mut state.list, range.clone(), targets);
    targets.main = detail;
    state.detail_page = detail.height.saturating_sub(2);
    if let Some(row) = report.rows().nth(selected) {
        render_daily_detail(frame, detail, row, *section, &mut state.detail_scroll);
    }
    if let Some(model) = &report.model {
        let model = format!("Model · {}", digest::terminal_field(model));
        frame.render_widget(
            Paragraph::new(truncate_name(&model, width)).style(theme::dim()),
            footer,
        );
    }
}

fn render_sections(
    frame: &mut Frame,
    area: Rect,
    sections: &[(DigestSection, std::ops::Range<usize>)],
    selected: usize,
    quiet_count: usize,
    targets: &mut MouseTargets,
) {
    let width = usize::from(area.width);
    let compact_width: usize = sections
        .iter()
        .map(|(section, _)| section.label().width() + 2)
        .sum();
    let mut x = area.x;
    let mut spans = Vec::new();
    for (section, range) in sections {
        let active = range.contains(&selected);
        if !active && compact_width > width {
            continue;
        }
        let count = if *section == DigestSection::Quiet {
            quiet_count
        } else {
            range.len()
        };
        let label = if width >= compact_width.saturating_add(sections.len().saturating_mul(5)) {
            format!(" {} {count} ", section.label())
        } else {
            format!(" {} ", section.label())
        };
        let label = truncate_name(&label, usize::from(area.right().saturating_sub(x)));
        let cells = u16::try_from(label.width()).unwrap_or(u16::MAX);
        if cells > 0 {
            targets.rows.push((
                Rect::new(x, area.y, cells, area.height.min(1)),
                PaneRow::DigestReport(range.start),
            ));
        }
        x = x.saturating_add(cells);
        spans.push(Span::styled(
            label,
            if active {
                theme::selected_row(true)
            } else {
                theme::dim()
            },
        ));
    }
    frame.render_widget(Paragraph::new(Line::from(spans)), area);
}

fn render_daily_index(
    frame: &mut Frame,
    area: Rect,
    report: &DigestReport,
    state: &mut ListState,
    section: std::ops::Range<usize>,
    targets: &mut MouseTargets,
) {
    if area.is_empty() {
        return;
    }
    targets.digest_index = area;
    let row_height = if area.height >= 4 { 2 } else { 1 };
    let room = usize::from(area.height / row_height);
    let selected = state.selected().unwrap_or_default();
    let max_offset = section.end.saturating_sub(room).max(section.start);
    let offset = state
        .offset()
        .min(selected)
        .max(selected.saturating_add(1).saturating_sub(room))
        .clamp(section.start, max_offset);
    *state.offset_mut() = offset;

    let width = usize::from(area.width.saturating_sub(3));
    let rows = report
        .rows()
        .skip(offset)
        .take(room.min(section.end.saturating_sub(offset)));
    let mut local = ListState::default().with_selected(Some(selected.saturating_sub(offset)));
    let items = rows
        .enumerate()
        .map(|(i, row)| {
            let y = area.y.saturating_add(
                u16::try_from(i)
                    .unwrap_or(u16::MAX)
                    .saturating_mul(row_height),
            );
            targets.rows.push((
                Rect::new(area.x, y, area.width, row_height),
                PaneRow::DigestReport(offset.saturating_add(i)),
            ));
            let (title, context) = match row {
                DigestRow::NeedsYou(item) => (
                    item.snippet.clone(),
                    format!("{} › {}", item.guild, item.channel),
                ),
                DigestRow::Channel { server, channel } => (
                    channel.name.clone(),
                    format!(
                        "{} · {}",
                        server.name,
                        digest::plural(channel.messages, "message")
                    ),
                ),
                DigestRow::Quiet(_) => ("Quiet servers".into(), String::new()),
            };
            let title = truncate_name(&digest::terminal_field(&title), width);
            let mut lines = vec![Line::raw(title)];
            if row_height == 2 {
                lines.push(Line::styled(
                    truncate_name(&digest::terminal_field(&context), width),
                    theme::dim(),
                ));
            }
            ListItem::new(lines)
        })
        .collect::<Vec<_>>();
    let list = List::new(items)
        .highlight_symbol("› ")
        .highlight_style(theme::selected_item());
    frame.render_stateful_widget(list, area, &mut local);
    render_scrollbar(
        frame,
        area,
        section.len(),
        room,
        offset.saturating_sub(section.start),
    );
}

fn render_daily_detail(
    frame: &mut Frame,
    area: Rect,
    row: DigestRow<'_>,
    section: DigestSection,
    offset: &mut u16,
) {
    let title = match section {
        DigestSection::Mentions => "Mention",
        DigestSection::FollowUps => "Follow-up",
        DigestSection::Channels => "Summary",
        DigestSection::Quiet => "Quiet servers",
    };
    let block = Block::new()
        .title(Line::styled(title, theme::title()))
        .padding(Padding::new(0, 1, 1, 0));
    let inner = block.inner(area);
    let width = usize::from(inner.width.max(1));
    let mut lines = Vec::new();
    for line in details(row) {
        if line.spans.is_empty() {
            lines.push(Line::default());
        }
        // Each detail line carries one semantic style, including multiline body text.
        for span in line.spans {
            for paragraph in span.content.split('\n') {
                let text = digest::terminal_field(paragraph);
                lines.extend(
                    textwrap::wrap(&text, width)
                        .into_iter()
                        .map(|line| Line::styled(line.into_owned(), span.style)),
                );
            }
        }
    }
    let height = u16::try_from(lines.len()).unwrap_or(u16::MAX);
    *offset = (*offset).min(height.saturating_sub(inner.height));
    frame.render_widget(
        Paragraph::new(lines).scroll((*offset, 0)).block(block),
        area,
    );
    let bar_area = Rect::new(area.x, inner.y, area.width, inner.height);
    render_scrollbar(
        frame,
        bar_area,
        usize::from(height),
        usize::from(inner.height),
        usize::from(*offset),
    );
}

fn render_scrollbar(frame: &mut Frame, area: Rect, total: usize, visible: usize, offset: usize) {
    let remaining = total.saturating_sub(visible);
    if remaining == 0 || area.is_empty() {
        return;
    }
    let mut state = ScrollbarState::new(remaining.saturating_add(1))
        .position(offset.min(remaining))
        .viewport_content_length(visible);
    let bar = Scrollbar::new(ScrollbarOrientation::VerticalRight)
        .begin_symbol(None)
        .end_symbol(None)
        .thumb_symbol("┃")
        .track_symbol(Some("│"))
        .thumb_style(theme::count())
        .track_style(theme::divider());
    frame.render_stateful_widget(bar, area, &mut state);
}

fn details(row: DigestRow<'_>) -> Vec<Line<'_>> {
    match row {
        DigestRow::NeedsYou(item) => vec![
            Line::styled(
                format!("{} · {}", item.channel, item.guild),
                theme::unread_name(),
            ),
            Line::default(),
            Line::styled(
                format!("{}  {}", item.author, item.time),
                theme::attention(),
            ),
            Line::raw(item.snippet.as_str()),
            Line::default(),
            Line::styled(item.reason.as_str(), theme::dim()),
        ],
        DigestRow::Channel {
            server, channel, ..
        } => vec![
            Line::styled(
                format!("{} · {}", channel.name, server.name),
                theme::unread_name(),
            ),
            Line::styled(
                format!(
                    "{} · {}",
                    digest::plural(channel.messages, "message"),
                    digest::plural(channel.mentions as usize, "mention")
                ),
                theme::dim(),
            ),
            Line::default(),
            Line::raw(
                channel
                    .summary
                    .as_deref()
                    .or(channel.error.as_deref())
                    .unwrap_or("No AI summary"),
            ),
        ],
        DigestRow::Quiet(names) => vec![Line::raw(names.join(" · "))],
    }
}
