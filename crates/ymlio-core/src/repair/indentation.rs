//! Attempts that change the indentation.

use super::attempt::{Attempt, Attempts, LINE, Move};
use super::page::{Line, Page};
use crate::find::plural;
use crate::lines::spaces;
use std::ops::RangeInclusive;

const COST: u32 = 100;

pub(super) fn collect(attempts: &mut Attempts, number: usize) {
    let page = attempts.page;
    let Some(line) = page.line(number) else { return };
    if line.has_tab() {
        replace_tabs(attempts, number, &line);
        return;
    }
    if line.column > 0 && is_document_mark(line.content()) {
        let message = format!("the line with {} has spaces at its start", line.content());
        let attempt = Attempt::new(line.at(), "indented-mark", 60, message, "remove the spaces");
        attempts.add(attempt.replace(line.start, line.at(), ""));
    }
    beside_dash(attempts, number, &line);
    text_goes_on(attempts, number);
    uneven_keys(attempts, number, &line);
    keys_of_each_item(attempts, number, &line);
    let (deeper, group) = (page.end_of_deeper(number), page.end_of_group(number));
    let mut ends = vec![(number, 0), (deeper, 4), (group, 12)];
    let mut below = page.behind(number).filter_map(|below| page.line(below));
    if let Some(last) = page.behind(number).last()
        && below.all(|below| below.column >= line.column)
    {
        ends.push((last, 25));
    }
    ends.dedup_by_key(|(last, _)| *last);
    let stays = if line.column > 0 && is_usual_column(page, number, line.column) {
        18
    } else {
        0
    };
    for (place, wanted) in columns_near(page, number).into_iter().enumerate() {
        let content = line.content();
        if wanted == 0 && content == "..." || line.column == 0 && content.starts_with("---") {
            // a document marker only counts in the first column
            continue;
        }
        for (last, more) in &ends {
            let distance = u32::try_from(wanted.abs_diff(line.column).min(10)).unwrap_or(10);
            let unusual = if is_usual_column(page, number, wanted) { 0 } else { 25 };
            // the next key of the same map stays behind
            let is_divided = page
                .behind(*last)
                .next()
                .and_then(|next| page.line(next))
                .is_some_and(|next| next.column == line.column && next.is_item() == line.is_item());
            let apart = if is_divided { 16 } else { 0 };
            let weight = (last - number).checked_ilog2().map_or(0, |size| 2 * size);
            let cost =
                COST + 5 * distance + 3 * u32::try_from(place).unwrap_or(0) + more + weight + unusual + stays + apart;
            attempts.add(move_lines(page, number..=*last, &line, wanted, cost));
        }
    }
}

fn is_document_mark(content: &str) -> bool {
    content == "---" || content.starts_with("--- #")
}

fn columns_near(page: &Page, number: usize) -> Vec<usize> {
    const MOST_LINES: usize = 10;
    const MOST_COLUMNS: usize = 12;
    let own = page.line(number).map_or(0, |line| line.column);
    let mut columns: Vec<usize> = Vec::new();
    let lines = page.before(number).take(MOST_LINES).chain(page.behind(number).take(4));
    let is_item = page.line(number).is_some_and(|line| line.is_item());
    for line in lines.filter_map(|number| page.line(number)) {
        let (start, body) = (line.column, line.body().0);
        let first = if is_item { [start, body] } else { [body, start] };
        for column in first.into_iter().chain([start + page.step, start + 2]) {
            if column != own && !columns.contains(&column) {
                columns.push(column);
            }
        }
    }
    if own != 0 && !columns.contains(&0) {
        columns.push(0);
    }
    columns.truncate(MOST_COLUMNS);
    columns
}

/// Siblings start there, or it is the usual step from the parent.
fn is_usual_column(page: &Page, number: usize, wanted: usize) -> bool {
    let mut above = page.before(number).filter_map(|above| page.line(above));
    let Some(above) = above.find(|above| above.column <= wanted || above.body().0 <= wanted) else {
        return wanted == 0;
    };
    let (start, body) = (above.column, above.body().0);
    // a key with a value has nothing below it
    let is_parent = above
        .pair()
        .is_none_or(|pair| pair.value.is_empty() || pair.value.starts_with(['&', '!', '#']));
    wanted == start || wanted == body || is_parent && (wanted == body + page.step || wanted == start + page.step)
}

/// Moves lines so that the first one starts in the wanted column.
fn move_lines(page: &Page, lines: RangeInclusive<usize>, first: &Line, wanted: usize, cost: u32) -> Attempt {
    let own = first.column;
    let count = wanted.abs_diff(own);
    let last = *lines.end();
    let moved = lines
        .clone()
        .filter(|number| page.line(*number).is_some_and(|line| !line.is_blank()));
    let below = moved.count().saturating_sub(1);
    let way = if wanted > own { "few" } else { "many" };
    let what = if below == 0 {
        "this line has".to_string()
    } else {
        format!("this line and the {} below it have", plural(below, "line"))
    };
    let message = format!("{what} {} too {way} at the start", plural(count, "space"));
    let hint = if below == 0 && wanted == 0 {
        "remove all spaces before it".to_string()
    } else if below == 0 {
        format!("write {} before it", plural(wanted, "space"))
    } else if wanted > own {
        format!("add {} to each line down to line {LINE}", plural(count, "space"))
    } else {
        format!("remove {} from each line down to line {LINE}", plural(count, "space"))
    };
    let end = page.line(last).map_or(first.start, |line| line.start);
    let attempt = Attempt::new(first.at(), "wrong-indentation", cost, message, hint).name_line(end);
    attempt.move_lines(Move {
        first: *lines.start(),
        last,
        from: own,
        to: wanted,
    })
}

/// The keys of one item start in different columns.
fn uneven_keys(attempts: &mut Attempts, number: usize, line: &Line) {
    let page = attempts.page;
    let item = [number].into_iter().chain(page.before(number).take(30)).find(|above| {
        page.line(*above)
            .is_some_and(|above| above.is_item() && (above.column < line.column || line.is_item()))
    });
    let Some((item, dash)) = item.and_then(|item| page.line(item).map(|line| (item, line))) else {
        return;
    };
    let wanted = dash.body().0;
    if dash.pair().is_none_or(|pair| pair.value.is_empty()) || wanted == dash.column {
        return;
    }
    let mut moves: Vec<Move> = Vec::new();
    let mut first = None;
    // the column of the last key and its new column
    let mut open: Option<usize> = None;
    for below in page.behind(item).take(200) {
        let Some(other) = page.line(below).filter(|other| other.column > dash.column) else {
            break;
        };
        let may_be_key = other.is_like_key() && !other.is_item();
        let from = match open {
            Some(from) if other.column > from || other.is_item() => from,
            _ if may_be_key => *open.insert(other.column),
            _ => return,
        };
        if from != wanted {
            first.get_or_insert(other);
            moves.push(Move {
                first: below,
                last: below,
                from,
                to: wanted,
            });
        }
    }
    let Some(first) = first else { return };
    let columns: Vec<usize> = moves.iter().map(|lines| lines.from).collect();
    if columns.iter().all(|column| Some(column) == columns.first()) {
        return;
    }
    let message = "the keys of this item start in different columns";
    let hint = format!(
        "start each key of the item in column {}, below the first letter after the dash",
        wanted + 1
    );
    let attempt = Attempt::new(first.at(), "wrong-indentation", COST + 15, message, hint);
    attempts.add(moves.into_iter().fold(attempt, Attempt::move_lines));
}

/// `- name: web` with the next key too far to the right, in several items of the same list.
fn keys_of_each_item(attempts: &mut Attempts, number: usize, line: &Line) {
    let page = attempts.page;
    let item_above = |number: usize| {
        let above = page.before(number).next().and_then(|above| page.line(above))?;
        (above.is_item() && above.value().is_some()).then_some(above)
    };
    let Some(item) = item_above(number).filter(|item| item.body().0 != line.column) else {
        return;
    };
    let wanted = item.body().0;
    let is_same = |number: &usize| {
        let has_same_column = page
            .line(*number)
            .is_some_and(|other| other.column == line.column && other.is_like_key());
        has_same_column
            && item_above(*number).is_some_and(|other| other.column == item.column && other.body().0 == wanted)
    };
    let places: Vec<usize> = page.solid.iter().copied().filter(is_same).collect();
    let Some(first) = places
        .first()
        .and_then(|first| page.line(*first))
        .filter(|_| places.len() > 1)
    else {
        return;
    };
    let way = if wanted > line.column { "few" } else { "many" };
    let count = plural(wanted.abs_diff(line.column), "space");
    let others = plural(places.len() - 1, "more item");
    let message = format!("the keys below this item have {count} too {way} at the start, here and in {others}");
    let hint = "start each key of an item below the first letter after its dash";
    let attempt = Attempt::new(first.at(), "wrong-indentation", COST + 5, message, hint);
    let moves = places.iter().map(|place| Move {
        first: *place,
        last: page.end_of_group(*place),
        from: line.column,
        to: wanted,
    });
    attempts.add(moves.fold(attempt, Attempt::move_lines));
}

/// The second line of a long value is not indented.
fn text_goes_on(attempts: &mut Attempts, number: usize) {
    let page = attempts.page;
    let is_rest = |line: &Line| {
        !line.is_like_key() && !line.is_item() && !line.content().starts_with(['-', '[', '{', '}', ']', '.'])
    };
    let mut moves = Vec::new();
    let mut first = None;
    let mut owner: Option<Line> = None;
    for below in page
        .before(number)
        .next()
        .into_iter()
        .chain([number])
        .chain(page.behind(number))
        .take(2000)
    {
        let Some(line) = page.line(below) else { break };
        let wanted = owner.map(|owner| owner.column + page.step);
        match wanted {
            Some(wanted) if is_rest(&line) && line.column < wanted => {
                first.get_or_insert(line);
                moves.push(Move {
                    first: below,
                    last: below,
                    from: line.column,
                    to: wanted,
                });
            }
            _ => owner = line.pair().is_some_and(|pair| !pair.value.is_empty()).then_some(line),
        }
    }
    let Some(first) = first else { return };
    let message = "this line belongs to the value above, so it needs spaces at its start";
    let column = moves.first().map_or(page.step, |lines| lines.to);
    let hint = match moves.len() {
        1 => format!("write {} before it", plural(column, "space")),
        count => format!(
            "write {} before it and before {} of this kind",
            plural(column, "space"),
            plural(count - 1, "more line")
        ),
    };
    let attempt = Attempt::new(first.at(), "text-not-indented", COST, message, hint);
    attempts.add(moves.into_iter().fold(attempt, Attempt::move_lines));
}

/// The keys of an item are in the column of its dash.
fn beside_dash(attempts: &mut Attempts, number: usize, line: &Line) {
    let page = attempts.page;
    // the mistake can be reported at the next dash or at the line after it
    let first = if line.is_item() {
        page.before(number)
            .take_while(|above| page.line(*above).is_some_and(|above| above.column >= line.column))
            .find(|above| {
                page.line(*above)
                    .is_some_and(|above| above.is_item() && above.column == line.column)
            })
    } else {
        page.before(number)
            .filter_map(|above| page.line(above).map(|line| (above, line)))
            .take_while(|(_, above)| above.column >= line.column)
            .find(|(_, above)| above.column == line.column && above.is_item())
            .map(|(above, _)| above)
    };
    let Some(first) = first else { return };
    let Some(item) = page.line(first) else { return };
    let width = item.body().0 - item.column;
    if width == 0 {
        return;
    }
    let mut moves = Vec::new();
    let (mut place, mut is_moving, mut items) = (None, false, 1);
    let mut known: Vec<&str> = Vec::new();
    let mut open: Vec<Move> = Vec::new();
    for below in page.behind(first) {
        let Some(other) = page.line(below) else { break };
        if other.column < item.column {
            break;
        }
        if other.column == item.column {
            if other.is_item() {
                moves.append(&mut open);
                is_moving = false;
                items += 1;
                continue;
            }
            let key = other.pair().map_or("", |pair| pair.key);
            if items > 1 && !known.contains(&key) {
                // a key of the map around the list
                break;
            }
            known.push(key);
            is_moving = true;
        }
        if is_moving {
            place.get_or_insert(other);
            open.push(Move {
                first: below,
                last: below,
                from: 0,
                to: width,
            });
        }
    }
    moves.append(&mut open);
    let Some(place) = place else { return };
    let message = format!(
        "this line belongs to the item above, so it needs {} more at its start",
        plural(width, "space")
    );
    let count = moves.len();
    let hint = if count == 1 {
        "start it below the first letter after the dash".to_string()
    } else {
        format!(
            "start it and {} below the first letter after the dash",
            plural(count - 1, "more line")
        )
    };
    // a list in the column of its key can be followed by other keys of the map
    let cost = if page.is_list_of_key_above(first) {
        COST + 35
    } else {
        COST - 5
    };
    let attempt = Attempt::new(place.at(), "beside-dash", cost, message, hint);
    attempts.add(moves.into_iter().fold(attempt, Attempt::move_lines));
}

const TAB: &str = "a tab is used for the indentation, but YAML allows only spaces there";

fn spaces_and_no_tab(column: usize) -> String {
    format!("write {} and no tab", plural(column, "space"))
}

/// The column of the text if a tab is this wide.
fn width(line: &Line, tab: usize) -> usize {
    let before = line.text.get(..line.margin()).unwrap_or_default();
    before.bytes().map(|byte| if byte == b'\t' { tab } else { 1 }).sum()
}

fn replace_tabs(attempts: &mut Attempts, number: usize, line: &Line) {
    let page = attempts.page;
    tabs_below_keys(attempts, number, line);
    for (place, tab) in [page.step, 2, 4, 8].into_iter().enumerate() {
        let cost = 60 + 3 * u32::try_from(place).unwrap_or(0);
        attempts.add_everywhere(number, move |line| {
            let column = width(line, tab);
            let attempt = Attempt::new(line.at(), "tab", cost, TAB, spaces_and_no_tab(column));
            line.has_tab()
                .then(|| attempt.replace(line.start, line.content_at(), spaces(column)))
        });
    }
    // a tab can mean any column, most likely that of the line above
    let mut columns = columns_near(page, number);
    if line.column > 0 && is_usual_column(page, number, line.column) {
        let above = page.before(number).next().and_then(|above| page.line(above));
        let is_below_deeper = above.is_some_and(|above| above.column > line.column);
        columns.insert(columns.len().min(usize::from(is_below_deeper)), line.column);
    }
    for (place, column) in columns.into_iter().enumerate() {
        let hint = match column {
            0 => "remove all spaces and tabs before it".to_string(),
            _ => spaces_and_no_tab(column),
        };
        let cost = 57 + 4 * u32::try_from(place).unwrap_or(0);
        let attempt = Attempt::new(line.at(), "tab", cost, TAB, hint);
        attempts.add(attempt.replace(line.start, line.content_at(), spaces(column)));
    }
}

/// Lines with tabs below a key without a value belong to it, also if one tab is not deep enough for that.
fn tabs_below_keys(attempts: &mut Attempts, number: usize, line: &Line) {
    let page = attempts.page;
    let (mut above, mut more, mut is_deeper) = (None::<Line>, 0, false);
    let mut column = 0;
    let mut edits = Vec::new();
    for (place, other) in page.lines.iter().enumerate() {
        if other.is_blank() || other.is_block_text {
            continue;
        }
        if !other.has_tab() {
            above = Some(*other).filter(|other| !other.is_comment()).or(above);
            more = 0;
            continue;
        }
        let usual = width(other, page.step);
        if let Some(key) = above
            .take()
            .filter(|above| above.pair().is_some_and(|pair| pair.value.is_empty()))
        {
            more = (key.body().0 + page.step).saturating_sub(usual);
            is_deeper |= more > 0;
        }
        if place == number {
            column = usual + more;
        }
        edits.push((other.start, other.content_at(), usual + more));
    }
    if is_deeper {
        let message = match edits.len() {
            1 => TAB.to_string(),
            count => format!("{TAB}, here and on {}", plural(count - 1, "more line")),
        };
        let attempt = Attempt::new(line.at(), "tab", 55, message, spaces_and_no_tab(column));
        let replace = |attempt: Attempt, (start, end, column)| attempt.replace(start, end, spaces(column));
        attempts.add(edits.into_iter().fold(attempt, replace));
    }
}
