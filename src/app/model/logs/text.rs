//! The log on screen, prepared once per content change rather than per frame.
//!
//! ANSI escape sequences are taken out of the text and kept as style runs, so
//! search offsets and wrapping only ever see the text the user sees. The rows
//! each line wraps to are cached per width.

use std::ops::Range;

use ansi_to_tui::IntoText;
use ratatui::{
    style::{Color, Style},
    text::{Line, Span},
    widgets::{Paragraph, Wrap},
};
use unicode_segmentation::GraphemeCursor;

use crate::ui::theme::theme;

use super::search::SearchData;

// `trim: false` keeps leading whitespace on wrapped rows, so indentation in
// stack traces, JSON and nested log output survives wrapping.
pub const WRAP: Wrap = Wrap { trim: false };

/// The text of one log, with its styles and its wrapped layout.
#[derive(Debug, Default)]
pub struct LogText {
    /// The log without escape sequences; every line ends in `\n`.
    plain: String,
    /// Byte range of each line in `plain`, without its line ending.
    lines: Vec<Range<usize>>,
    /// Styles set by escape sequences, and the colors of levels, ordered by
    /// position.
    styles: Vec<StyleRun>,
    layout: Layout,
}

/// A styled part of a line, as byte offsets within that line.
#[derive(Debug)]
struct StyleRun {
    line: usize,
    range: Range<usize>,
    style: Style,
}

/// Where each line starts, in wrapped rows, at one width.
#[derive(Debug, Default)]
struct Layout {
    width: u16,
    /// First row of each line, then the total. Empty until first wrapped.
    row_starts: Vec<usize>,
}

impl LogText {
    pub fn new(content: &str) -> Self {
        let mut text = Self {
            plain: String::with_capacity(content.len() + 1),
            ..Self::default()
        };
        // Parsing copies every span, so only do it when there is one to find.
        let parsed = content
            .contains('\u{1b}')
            .then(|| content.into_text().ok())
            .flatten();
        if let Some(parsed) = parsed {
            for line in &parsed.lines {
                text.push_line(line.spans.iter().map(|s| (s.content.as_ref(), s.style)));
            }
        } else {
            for line in content.lines() {
                text.push_line([(line, Style::default())]);
            }
        }
        text
    }

    fn push_line<'a>(&mut self, spans: impl IntoIterator<Item = (&'a str, Style)>) {
        let start = self.plain.len();
        let first_run = self.styles.len();
        for (content, style) in spans {
            let from = self.plain.len() - start;
            self.plain.push_str(content);
            if style != Style::default() {
                self.styles.push(StyleRun {
                    line: self.lines.len(),
                    range: from..self.plain.len() - start,
                    style,
                });
            }
        }
        if let Some((range, color)) = level(&self.plain[start..]) {
            let runs = &self.styles[first_run..];
            let next = runs.partition_point(|run| run.range.end <= range.start);
            // A level the log already gave a style keeps it.
            if runs
                .get(next)
                .is_none_or(|run| run.range.start >= range.end)
            {
                let run = StyleRun {
                    line: self.lines.len(),
                    range,
                    style: Style::new().fg(color),
                };
                self.styles.insert(first_run + next, run);
            }
        }
        self.lines.push(start..self.plain.len());
        self.plain.push('\n');
    }

    /// The text as shown, which is what a search looks through.
    pub fn plain(&self) -> &str {
        &self.plain
    }

    /// Lay the lines out at `width`, unless they already are.
    // ponytail: a log that grew is laid out from the top again; keep the rows
    // of the lines it already had if following very large logs stutters
    pub fn wrap(&mut self, width: u16) {
        if self.layout.width == width && !self.layout.row_starts.is_empty() {
            return;
        }
        let mut rows = 0;
        let mut row_starts = Vec::with_capacity(self.lines.len() + 1);
        row_starts.push(0);
        for line in &self.lines {
            rows += row_count(&self.plain[line.clone()], width);
            row_starts.push(rows);
        }
        self.layout = Layout { width, row_starts };
    }

    /// Total number of wrapped rows.
    pub fn rows(&self) -> usize {
        self.layout.row_starts.last().copied().unwrap_or(0)
    }

    /// The first wrapped row of `line`, or the end for a line past the last.
    pub fn row_of(&self, line: usize) -> usize {
        let start = self.layout.row_starts.get(line).copied();
        start.unwrap_or_else(|| self.rows())
    }

    /// The lines that cover `height` rows from `row` on, and how many rows of
    /// the first one lie above `row`.
    pub fn visible(
        &self,
        row: usize,
        height: u16,
        search: Option<&SearchData>,
    ) -> (Vec<Line<'_>>, usize) {
        let starts = &self.layout.row_starts;
        let first = starts.partition_point(|&s| s <= row).saturating_sub(1);
        let end = starts
            .partition_point(|&s| s < row + usize::from(height))
            .min(self.lines.len());
        let lines = (first..end).map(|line| self.line(line, search)).collect();
        (lines, row - self.row_of(first).min(row))
    }

    /// One line with its own styles, and the search matches on top of them.
    fn line(&self, index: usize, search: Option<&SearchData>) -> Line<'_> {
        let text = &self.plain[self.lines[index].clone()];
        let snap = Snap::new(text);
        // Both stay in order, and a style run never overlaps the next.
        let styles: Vec<_> = on_line(&self.styles, index, |run| run.line)
            .iter()
            .map(|run| (snap.up(run.range.start)..snap.up(run.range.end), run.style))
            .collect();
        let t = theme();
        let current = search.and_then(SearchData::current_match);
        let matches: Vec<_> = search
            .map_or(&[][..], |s| on_line(&s.matches, index, |m| m.line))
            .iter()
            .map(|m| {
                let style = if current == Some(*m) {
                    t.search_current_match_style
                } else {
                    t.search_match_style
                };
                (snap.down(m.start)..snap.up(m.end), style)
            })
            .collect();

        // Cut the line wherever a style or a match starts or ends; each piece
        // in between then has a single style.
        let mut cuts = vec![0, text.len()];
        for (range, _) in styles.iter().chain(&matches) {
            cuts.extend([range.start, range.end]);
        }
        cuts.sort_unstable();
        cuts.dedup();

        cuts.windows(2)
            .filter_map(|cut| {
                let (start, end) = (cut[0], cut[1]);
                let style = style_at(&styles, start).patch(style_at(&matches, start));
                Some(Span::styled(text.get(start..end)?, style))
            })
            .collect()
    }
}

/// Where the level of `line` is, and its color, if it is a warning or worse.
///
/// Reads the format of Airflow 2, `[time] {file:line} LEVEL - message`, where
/// `{file:line}` may be missing. The levels of Airflow 3 already have a color
/// when they get here.
fn level(line: &str) -> Option<(Range<usize>, Color)> {
    let (_, mut rest) = line.strip_prefix('[')?.split_once("] ")?;
    if let Some(source) = rest.strip_prefix('{') {
        (_, rest) = source.split_once("} ")?;
    }
    let (word, _) = rest.split_once(" - ")?;
    let color = match word {
        "ERROR" | "CRITICAL" => theme().state_failed,
        "WARNING" => theme().state_up_for_retry,
        _ => return None,
    };
    let start = line.len() - rest.len();
    Some((start..start + word.len(), color))
}

/// The style of the range that covers `at`, from ranges in order.
fn style_at(ranges: &[(Range<usize>, Style)], at: usize) -> Style {
    let next = ranges.partition_point(|(range, _)| range.end <= at);
    match ranges.get(next) {
        Some((range, style)) if range.contains(&at) => *style,
        _ => Style::default(),
    }
}

/// Moves offsets in a line to the edges of the characters the user sees.
///
/// Cutting an emoji made of several code points in two makes it wider, and the
/// line would then wrap to more rows than `row_count` found.
struct Snap<'a> {
    text: &'a str,
    /// In ASCII text every offset already is an edge.
    ascii: bool,
}

impl<'a> Snap<'a> {
    fn new(text: &'a str) -> Self {
        Self {
            text,
            ascii: text.is_ascii(),
        }
    }

    /// A cursor at `at`, if that is inside a character.
    fn inside(&self, at: usize) -> Option<GraphemeCursor> {
        // Also false past the end, for a match that no longer fits the line.
        if self.ascii || !self.text.is_char_boundary(at) {
            return None;
        }
        let mut cursor = GraphemeCursor::new(at, self.text.len(), true);
        let is_edge = cursor.is_boundary(self.text, 0).unwrap_or(true);
        (!is_edge).then_some(cursor)
    }

    fn down(&self, at: usize) -> usize {
        self.inside(at)
            .and_then(|mut cursor| cursor.prev_boundary(self.text, 0).ok()?)
            .unwrap_or(at)
    }

    fn up(&self, at: usize) -> usize {
        self.inside(at)
            .and_then(|mut cursor| cursor.next_boundary(self.text, 0).ok()?)
            .unwrap_or(at)
    }
}

/// The items of `line`, from a slice ordered by line.
fn on_line<T>(items: &[T], line: usize, line_of: impl Fn(&T) -> usize) -> &[T] {
    let start = items.partition_point(|item| line_of(item) < line);
    let len = items[start..].partition_point(|item| line_of(item) == line);
    &items[start..start + len]
}

/// How many rows `line` takes at `width`, as `Paragraph` wraps it.
fn row_count(line: &str, width: u16) -> usize {
    // An ASCII line is at most as wide as it is long. Most lines fit, and
    // running the wrapper on them is what makes a large log slow.
    if line.is_ascii() && line.len() <= usize::from(width) {
        return 1;
    }
    Paragraph::new(line).wrap(WRAP).line_count(width)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::model::logs::search::find_matches;

    fn search(text: &LogText, query: &str, current: usize) -> SearchData {
        SearchData {
            query: query.to_string(),
            matches: find_matches(text.plain(), query),
            current,
        }
    }

    fn contents<'a>(line: &'a Line) -> Vec<&'a str> {
        line.spans.iter().map(|s| s.content.as_ref()).collect()
    }

    #[test]
    fn highlights_every_occurrence_and_marks_the_current_one() {
        let text = LogText::new("error and error");
        for current in [0, 1] {
            let line = text.line(0, Some(&search(&text, "error", current)));
            assert_eq!(contents(&line), ["error", " and ", "error"]);
            let (hit, other) = if current == 0 { (0, 2) } else { (2, 0) };
            assert_eq!(line.spans[hit].style, theme().search_current_match_style);
            assert_eq!(line.spans[other].style, theme().search_match_style);
        }
    }

    #[test]
    fn matches_are_highlighted_on_their_own_line_only() {
        let text = LogText::new("foo\nbar error\nbaz");
        let data = search(&text, "error", 0);
        assert_eq!(contents(&text.line(0, Some(&data))), ["foo"]);
        assert_eq!(contents(&text.line(1, Some(&data))), ["bar ", "error"]);
        assert_eq!(contents(&text.line(2, Some(&data))), ["baz"]);
    }

    #[test]
    fn matches_past_the_end_of_a_line_are_skipped() {
        let long = LogText::new("a long enough line with error");
        let data = search(&long, "error", 0);
        assert_eq!(
            contents(&LogText::new("short").line(0, Some(&data))),
            ["short"]
        );
    }

    #[test]
    fn escape_sequences_become_styles() {
        let text = LogText::new("\u{1b}[31mred\u{1b}[0m plain\n\u{1b}[32mgreen\nstill\u{1b}[0m");
        assert_eq!(text.plain(), "red plain\ngreen\nstill\n");

        let first = text.line(0, None);
        assert_eq!(contents(&first), ["red", " plain"]);
        assert_eq!(first.spans[0].style.fg, Some(Color::Red));
        assert_eq!(first.spans[1].style, Style::default());
        // A color stays on until it is reset, also across lines
        assert_eq!(text.line(2, None).spans[0].style.fg, Some(Color::Green));
    }

    #[test]
    fn the_level_of_a_line_is_colored() {
        let t = theme();
        for (level, color) in [
            ("ERROR", t.state_failed),
            ("CRITICAL", t.state_failed),
            ("WARNING", t.state_up_for_retry),
        ] {
            for before in [
                "[2026-12-30T05:00:01.123+0000] {taskinstance.py:1234} ",
                "[2026-12-30T05:00:01.123+0000] ",
            ] {
                let text = LogText::new(&format!("first\n{before}{level} - it broke"));
                let line = text.line(1, None);
                assert_eq!(contents(&line), [before, level, " - it broke"]);
                assert_eq!(line.spans[1].style, Style::new().fg(color));
                assert_eq!(line.spans[2].style, Style::default());
            }
        }
    }

    #[test]
    fn a_level_word_elsewhere_in_a_line_is_not_colored() {
        for content in [
            "[2026-12-30T05:00:01.123+0000] {task.py:1} INFO - got ERROR - retrying",
            "[2026-12-30T05:00:01.123+0000] {task.py:1} INFO - [now] {job.py:2} ERROR - nested",
            "[2026-12-30T05:00:01.123+0000] {task.py:1} ERRORS - not a level",
            "ERROR - no time before it",
            "ValueError: ERROR - bad row",
            "[",
            "[] {",
        ] {
            assert_eq!(contents(&LogText::new(content).line(0, None)), [content]);
        }
    }

    #[test]
    fn a_level_that_has_a_color_keeps_it() {
        for content in [
            // As flowrs-airflow writes the structured messages of Airflow 3
            "2026-12-17T00:02:08Z \u{1b}[35mERROR\u{1b}[0m Task failed",
            "[2026-12-17T00:02:08Z] {task.py:1} \u{1b}[35mERROR\u{1b}[0m - Task failed",
        ] {
            let text = LogText::new(content);
            let line = text.line(0, None);
            assert_eq!(line.spans[1].content, "ERROR");
            assert_eq!(line.spans[1].style.fg, Some(Color::Magenta));
        }
    }

    #[test]
    fn a_level_is_colored_between_other_colors() {
        let text = LogText::new(
            "[\u{1b}[34mnow\u{1b}[0m] {task.py:1} ERROR - \u{1b}[32mgreen\u{1b}[0m end",
        );
        let line = text.line(0, None);
        assert_eq!(
            contents(&line),
            [
                "[",
                "now",
                "] {task.py:1} ",
                "ERROR",
                " - ",
                "green",
                " end"
            ]
        );
        assert_eq!(line.spans[1].style.fg, Some(Color::Blue));
        assert_eq!(line.spans[3].style.fg, Some(theme().state_failed));
        assert_eq!(line.spans[5].style.fg, Some(Color::Green));
    }

    #[test]
    fn search_matches_show_on_top_of_a_level() {
        let t = theme();
        let text = LogText::new("[now] {task.py:1} ERROR - an error");
        for (current, highlight) in [(0, t.search_current_match_style), (1, t.search_match_style)] {
            let line = text.line(0, Some(&search(&text, "error", current)));
            assert_eq!(line.spans[1].content, "ERROR");
            assert_eq!(
                line.spans[1].style,
                Style::new().fg(t.state_failed).patch(highlight)
            );
        }
    }

    #[test]
    fn search_matches_text_that_changes_color_halfway() {
        let text = LogText::new("an \u{1b}[31mer\u{1b}[34mror\u{1b}[0m");
        let line = text.line(0, Some(&search(&text, "error", 0)));
        assert_eq!(contents(&line), ["an ", "er", "ror"]);
        let modifier = theme().search_current_match_style.add_modifier;
        assert!(line.spans[1].style.add_modifier.contains(modifier));
        assert!(line.spans[2].style.add_modifier.contains(modifier));
    }

    #[test]
    fn cuts_do_not_split_a_character_that_is_several_code_points() {
        let woman_coder = "\u{1f469}\u{200d}\u{1f4bb}";
        // Colored from the middle of the first one on
        let colored = format!("\u{1f469}\u{1b}[31m\u{200d}\u{1f4bb}\u{1b}[0m{woman_coder}");
        for (content, query) in [
            (woman_coder.repeat(9), "\u{1f469}"),
            (woman_coder.repeat(9), "\u{1f4bb}"),
            (colored, "none"),
        ] {
            let mut text = LogText::new(&content);
            let width = u16::try_from(content.matches('\u{1f469}').count() * 2).unwrap();
            text.wrap(width);
            let line = text.line(0, Some(&search(&text, query, 0)));
            assert!(line
                .spans
                .iter()
                .all(|s| s.content.starts_with('\u{1f469}')));
            if query != "none" {
                assert_eq!(line.spans[0].style, theme().search_current_match_style);
            }
            let drawn = Paragraph::new(line.clone()).wrap(WRAP).line_count(width);
            assert_eq!(drawn, text.rows(), "{query:?}");
        }
    }

    #[test]
    fn row_counts_match_the_paragraph_that_shows_them() {
        for line in [
            "",
            " ",
            "short",
            "exactly 10",
            "exactly 10 ",
            "tab\tstop",
            "some words that wrap around",
            "    indented",
            "\u{e9}\u{e9}\u{e9}",
            "\u{65e5}\u{672c}\u{8a9e}\u{65e5}\u{672c}\u{8a9e}",
        ] {
            assert_eq!(
                row_count(line, 10),
                Paragraph::new(line).wrap(WRAP).line_count(10),
                "{line:?}"
            );
        }
    }

    #[test]
    fn visible_lines_cover_the_viewport() {
        // Rows: 0-2 long, 3 short, 4 target
        let mut text = LogText::new(&format!("{}\nshort\ntarget", "x".repeat(25)));
        text.wrap(10);
        assert_eq!(text.rows(), 5);
        assert_eq!([0, 1, 2, 9].map(|line| text.row_of(line)), [0, 3, 4, 5]);

        let (lines, above) = text.visible(2, 2, None);
        assert_eq!((lines.len(), above), (2, 2)); // end of the long line, short
        let (lines, above) = text.visible(3, 10, None);
        assert_eq!((lines.len(), above), (2, 0));

        // Another width lays the text out again
        text.wrap(30);
        assert_eq!(text.rows(), 3);
    }

    #[test]
    fn an_empty_log_has_no_lines() {
        let mut text = LogText::new("");
        text.wrap(10);
        assert_eq!(text.rows(), 0);
        assert_eq!(text.visible(0, 10, None).0.len(), 0);
    }
}
