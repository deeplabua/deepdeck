//! Finding a project among many: a strip of names under the header on a
//! narrow panel, a column at the left on a wide one. Pure functions.

use deepdeck_core::{AgentState, Board, ProjectId, ProjectView};
use jiff::{SignedDuration, Timestamp};
use ratatui::layout::Rect;
use ratatui::style::Style;
use ratatui::text::{Line, Span};

use super::projects::{gutter, is_quiet, state_mark};
use super::strings::Strings;
use super::text::{fit, row, width};
use super::theme::Theme;

/// From this many columns the names stand in a column instead of the strip.
pub const WIDE: u16 = 100;
/// Width of that column, without its border.
pub const COLUMN: u16 = 28;
/// The strip never takes more rows than this.
const STRIP_ROWS: usize = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub enum Group {
    /// Blocked until the user answers.
    Asks,
    Working,
    /// The turn is over: a new task whenever the user likes.
    Done,
}

/// One project with a live agent.
#[derive(Debug, Clone)]
pub struct Entry {
    pub id: ProjectId,
    pub name: String,
    pub group: Group,
    mark: &'static str,
    style: Style,
    /// Live sessions in the project.
    sessions: usize,
    since: Timestamp,
}

/// Names on screen and where a click finds them.
#[derive(Debug, Default)]
pub struct Nav {
    pub lines: Vec<Line<'static>>,
    /// Relative to the top left corner of `lines`.
    pub hits: Vec<(Rect, ProjectId)>,
}

/// Closed terminals do not always say goodbye, so a silent session leaves the
/// names after two days; one that asked something, after a week.
fn is_live(p: &ProjectView, now: Timestamp) -> bool {
    !is_quiet(p)
        && p.headline().is_some_and(|a| {
            let days = if a.state.is_blocked() { 7 } else { 2 };
            !matches!(a.state, AgentState::Ended { .. })
                && now.duration_since(a.last_activity) < SignedDuration::from_hours(days * 24)
        })
}

/// Projects with a live agent: asking and working in the board's own order, so
/// names stay where they are, then done, the latest first.
pub fn entries(board: &Board, now: Timestamp, th: &Theme) -> Vec<Entry> {
    let mut out: Vec<Entry> = board
        .projects
        .iter()
        .filter(|p| is_live(p, now))
        .filter_map(|p| {
            let state = &p.headline()?.state;
            let (mark, style) = state_mark(state, th);
            Some(Entry {
                id: p.meta.id.clone(),
                name: p.meta.name.clone(),
                group: match state {
                    s if s.is_blocked() => Group::Asks,
                    AgentState::Working { .. } => Group::Working,
                    _ => Group::Done,
                },
                mark,
                style,
                sessions: p
                    .agents
                    .iter()
                    .filter(|a| !matches!(a.state, AgentState::Ended { .. }))
                    .count(),
                since: state.since(),
            })
        })
        .collect();
    out.sort_by_key(|e| {
        let latest = (e.group == Group::Done).then_some(std::cmp::Reverse(e.since));
        (e.group, latest)
    });
    out
}

fn name_style(e: &Entry, selected: bool, th: &Theme) -> Style {
    if selected {
        th.tab_active()
    } else {
        match e.group {
            Group::Asks => th.name(),
            Group::Working => Style::new(),
            Group::Done => th.dim(),
        }
    }
}

/// Chips in up to three rows, then a rule. `others`: projects without a live
/// agent; names that do not fit join them in the final "+N".
pub fn strip(
    entries: &[Entry],
    others: usize,
    selected: Option<&ProjectId>,
    total: usize,
    th: &Theme,
) -> Nav {
    let chip = |e: &Entry| {
        let count = if e.sessions > 1 {
            format!(" {}", e.sessions)
        } else {
            String::new()
        };
        let name = fit(&e.name, total.saturating_sub(5 + count.len()).max(1));
        (format!(" {} ", e.mark), format!("{name}{count} "))
    };
    let mut nav = Nav::default();
    let mut rows: Vec<Vec<Span<'static>>> = vec![Vec::new()];
    let mut x = 0;
    let mut placed = 0;
    for (i, e) in entries.iter().enumerate() {
        let (mark, name) = chip(e);
        let w = width(&mark) + width(&name);
        // Whatever stays hidden after this chip has to be counted at the end.
        let hidden = entries.len() - i - 1 + others;
        let more = if hidden > 0 {
            width(&format!(" +{hidden}")) + 1
        } else {
            0
        };
        let last = rows.len() == STRIP_ROWS;
        if x + w + if last { more } else { 0 } > total {
            if last {
                break;
            }
            if x > 0 {
                rows.push(Vec::new());
                x = 0;
                // The new row may be the last one and too narrow for the count.
                if rows.len() == STRIP_ROWS && w + more > total && hidden > 0 {
                    break;
                }
            }
        }
        nav.hits.push((
            Rect::new(to_u16(x), to_u16(rows.len() - 1), to_u16(w), 1),
            e.id.clone(),
        ));
        let row = rows.last_mut().expect("never empty");
        row.push(Span::styled(mark, e.style));
        row.push(Span::styled(
            name,
            name_style(e, selected == Some(&e.id), th),
        ));
        x += w;
        placed += 1;
    }
    let hidden = entries.len() - placed + others;
    if hidden > 0 {
        let more = format!(" +{hidden}");
        if x + width(&more) > total && rows.len() < STRIP_ROWS {
            rows.push(Vec::new());
        }
        rows.last_mut()
            .expect("never empty")
            .push(Span::styled(more, th.dim()));
    }
    nav.lines = rows.into_iter().map(Line::from).collect();
    nav.lines.push(Line::styled("─".repeat(total), th.dim()));
    nav
}

/// One name per row under its group's title, with how long it has been so.
#[allow(clippy::too_many_arguments)]
pub fn column(
    entries: &[Entry],
    others: usize,
    selected: Option<&ProjectId>,
    now: Timestamp,
    total: usize,
    height: usize,
    t: &Strings,
    th: &Theme,
) -> Nav {
    let mut lines = Vec::new();
    let mut hits: Vec<(usize, ProjectId)> = Vec::new();
    let mut group = None;
    for e in entries {
        if group != Some(e.group) {
            if group.is_some() {
                lines.push(Line::default());
            }
            let title = match e.group {
                Group::Asks => t.state_waiting,
                Group::Working => t.state_working,
                Group::Done => t.state_done,
            };
            lines.push(row(vec![Span::raw(" ")], title, th.dim(), None, total));
            group = Some(e.group);
        }
        let sel = selected == Some(&e.id);
        hits.push((lines.len(), e.id.clone()));
        let name = if e.sessions > 1 {
            format!("{} {}", e.name, e.sessions)
        } else {
            e.name.clone()
        };
        let ago = (t.ago)(now.duration_since(e.since).as_secs());
        lines.push(row(
            vec![
                gutter(sel, th),
                Span::styled(format!("{} ", e.mark), e.style),
            ],
            &name,
            name_style(e, sel, th),
            Some(Span::styled(format!("{ago} "), th.dim())),
            total,
        ));
    }
    if others > 0 {
        lines.push(Line::default());
        lines.push(Line::styled(format!(" +{others}"), th.dim()));
    }
    // Taller than the window: scrolled so that the selected name is visible.
    let at = hits
        .iter()
        .find(|(_, id)| selected == Some(id))
        .map_or(0, |(y, _)| *y);
    let skip = (at + 2)
        .saturating_sub(height)
        .min(lines.len().saturating_sub(height));
    Nav {
        lines: lines.into_iter().skip(skip).take(height).collect(),
        hits: hits
            .into_iter()
            .filter(|(y, _)| (skip..skip + height).contains(y))
            .map(|(y, id)| (Rect::new(0, to_u16(y - skip), to_u16(total), 1), id))
            .collect(),
    }
}

/// `p` + letters: names that start with them first, then names that contain them.
pub fn matches(board: &Board, typed: &str) -> Vec<ProjectId> {
    let typed = typed.trim().to_lowercase();
    let names: Vec<(String, &ProjectId)> = board
        .projects
        .iter()
        .filter(|p| !is_quiet(p))
        .map(|p| (p.meta.name.to_lowercase(), &p.meta.id))
        .collect();
    let starts = names.iter().filter(|(n, _)| n.starts_with(&typed));
    let contains = names
        .iter()
        .filter(|(n, _)| !n.starts_with(&typed) && n.contains(&typed));
    starts
        .chain(contains)
        .map(|(_, id)| (*id).clone())
        .collect()
}

fn to_u16(n: usize) -> u16 {
    u16::try_from(n).unwrap_or(u16::MAX)
}

#[cfg(test)]
mod tests {
    use std::path::Path;

    use deepdeck_core::{Event, EventBody, ProjectMeta, Source, fold};

    use super::super::strings::EN;
    use super::*;

    fn at(min: i64) -> Timestamp {
        Timestamp::from_second(1_793_430_000 + min * 60).unwrap()
    }

    fn project(name: &str, sessions: usize, state: &str) -> (ProjectMeta, Vec<Event>) {
        let mut events = Vec::new();
        for s in 0..sessions {
            let ev = |body| Event::new(at(0), Source::Claude, Some(format!("s{s}")), body);
            events.push(ev(EventBody::UserPrompt { text: "go".into() }));
            match state {
                "working" => {}
                "ended" => events.push(ev(EventBody::AgentEnded { reason: None })),
                reason => events.push(ev(EventBody::AgentWaiting {
                    text: "?".into(),
                    reason: Some(reason.into()),
                })),
            }
        }
        (ProjectMeta::for_root(&Path::new("/p").join(name)), events)
    }

    fn board() -> Board {
        let mut b = fold([
            project("Staggr", 4, "question"),
            project("reddit", 1, "permission_prompt"),
            project("DeepDeck", 1, "working"),
            project("Langur", 1, "idle_prompt"),
            project("Marketing", 3, "idle_prompt"),
            project("old", 1, "ended"),
        ]);
        b.sort(deepdeck_core::Order::Name);
        b
    }

    fn plain(nav: &Nav) -> Vec<String> {
        nav.lines
            .iter()
            .map(|l| l.spans.iter().map(|s| s.content.as_ref()).collect())
            .collect()
    }

    const TH: Theme = Theme { color: false };

    #[test]
    fn strip_wraps_and_counts_the_rest() {
        let e = entries(&board(), at(5), &TH);
        let nav = strip(&e, 1, None, 40, &TH);
        assert_eq!(
            plain(&nav),
            [
                " ? reddit  ? Staggr 4  ◐ DeepDeck ".to_owned(),
                " ● Langur  ● Marketing 3  +1".to_owned(),
                "─".repeat(40),
            ]
        );
        // A click on "Staggr" finds it; the second row starts over.
        assert_eq!(nav.hits[1], (Rect::new(10, 0, 12, 1), e[1].id.clone()));
        assert_eq!(nav.hits[3].0, Rect::new(0, 1, 10, 1));
    }

    #[test]
    fn strip_never_outgrows_its_rows_or_width() {
        let e = entries(&board(), at(5), &TH);
        for w in 14..60 {
            let nav = strip(&e, 2, None, w, &TH);
            let lines = plain(&nav);
            assert!(lines.len() <= STRIP_ROWS + 1, "{w}: {lines:#?}");
            assert!(lines.iter().all(|l| width(l) <= w), "{w}: {lines:#?}");
            // Shown and counted projects add up.
            let hidden = e.len() - nav.hits.len() + 2;
            assert!(
                lines.iter().any(|l| l.ends_with(&format!("+{hidden}"))),
                "{w}: {lines:#?}"
            );
        }
    }

    #[test]
    fn column_groups_by_state() {
        let e = entries(&board(), at(5), &TH);
        let nav = column(&e, 1, Some(&e[1].id), at(5), 28, 30, &EN, &TH);
        assert_eq!(
            plain(&nav),
            [
                " waiting for you",
                " ? reddit                5m ",
                "▌? Staggr 4              5m ",
                "",
                " working",
                " ◐ DeepDeck              5m ",
                "",
                " done",
                " ● Langur                5m ",
                " ● Marketing 3           5m ",
                "",
                " +1",
            ]
        );
        // A low window scrolls to the selected name.
        let low = column(&e, 1, Some(&e[4].id), at(5), 28, 4, &EN, &TH);
        assert_eq!(low.lines.len(), 4);
        assert!(low.hits.iter().any(|(r, id)| *id == e[4].id && r.y < 4));
    }

    #[test]
    fn silent_sessions_leave_the_names() {
        let names = |days: i64| -> Vec<String> {
            entries(&board(), at(days * 24 * 60), &TH)
                .into_iter()
                .map(|e| e.name)
                .collect()
        };
        assert_eq!(names(1).len(), 5);
        assert_eq!(
            names(3),
            ["reddit", "Staggr"],
            "still waiting for an answer"
        );
        assert!(names(8).is_empty());
    }

    #[test]
    fn typed_letters_find_a_project() {
        let b = board();
        let names = |typed: &str| -> Vec<String> {
            matches(&b, typed)
                .iter()
                .map(|id| {
                    let p = b.projects.iter().find(|p| &p.meta.id == id).unwrap();
                    p.meta.name.clone()
                })
                .collect()
        };
        assert_eq!(names("d"), ["DeepDeck", "old", "reddit"]);
        assert_eq!(names("STA"), ["Staggr"]);
        assert!(names("zzz").is_empty());
    }
}
