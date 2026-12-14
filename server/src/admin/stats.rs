//! Analytics from the database: the `/stats` page (totals, rounds by day,
//! maps, leaders and single-round records) and the extra sections of a
//! player's page (totals, rating over time, maps, rivals). Charts are inline
//! SVG built here and coloured by the page's CSS, so they follow its themes.

use std::fmt::Write as _;

use axum::extract::State;
use axum::response::{IntoResponse, Response};
use rusqlite::{Connection, OptionalExtension, Params};

use super::{duration, esc, kd, page, pct, query, time_html, Shared, WON};

/// Leaders need this many rounds, so one lucky round doesn't top a table.
const MIN_ROUNDS: i64 = 5;
/// Accuracy and headshot leaders need this many hitscan shots.
const MIN_SHOTS: i64 = 50;
/// The best accuracy in one round needs this many.
const MIN_ROUND_SHOTS: i64 = 20;
/// How many days with rounds the stats page charts.
const DAYS: i64 = 30;

/// Sums over the rounds finished by one player, or on one map. `key` is the
/// player's name or the map.
#[derive(Debug, Clone, Default, PartialEq)]
pub(super) struct Totals {
    pub key: String,
    /// The player's row in `players`, in a player's totals.
    pub player: i64,
    pub rounds: i64,
    pub wins: i64,
    pub kills: i64,
    pub deaths: i64,
    pub shots: i64,
    pub hits: i64,
    pub headshots: i64,
    /// The lengths of those rounds added up: time spent in rounds, if the
    /// player was there from the start.
    pub secs: i64,
}

impl Totals {
    fn rate(&self, n: i64) -> f64 {
        n as f64 / self.rounds.max(1) as f64
    }
}

/// One row per `group` (SQL, like `key`), over the `match_players` rows
/// that `filter` (a WHERE clause, or empty) keeps.
fn totals_by(c: &Connection, group: &str, key: &str, filter: &str, params: impl Params) -> rusqlite::Result<Vec<Totals>> {
    let sql = format!(
        "SELECT {key}, count(*), sum({WON}), sum(mp.kills), sum(mp.deaths), sum(mp.shots),
                sum(mp.hits), sum(mp.headshots), sum(m.ended_at - m.started_at), min(p.id)
         FROM match_players mp JOIN players p ON p.id = mp.player_id JOIN matches m ON m.id = mp.match_id
         {filter} GROUP BY {group} ORDER BY count(*) DESC, {key}"
    );
    let mut stmt = c.prepare(&sql)?;
    let rows = stmt.query_map(params, |r| {
        Ok(Totals {
            key: r.get(0)?,
            rounds: r.get(1)?,
            wins: r.get(2)?,
            kills: r.get(3)?,
            deaths: r.get(4)?,
            shots: r.get(5)?,
            hits: r.get(6)?,
            headshots: r.get(7)?,
            secs: r.get(8)?,
            player: r.get(9)?,
        })
    })?;
    rows.collect()
}

/// Each round's player count and kills, to join onto `matches`.
const ROUND_SUMS: &str =
    "JOIN (SELECT match_id, count(*) AS players, sum(kills) AS kills FROM match_players GROUP BY match_id) s
     ON s.match_id = m.id";

pub(super) struct Overview {
    rounds: i64,
    secs: i64,
    players: Vec<Totals>,
    /// Newest first.
    days: Vec<Day>,
    maps: Vec<MapRow>,
    records: Vec<Record>,
}

struct Day {
    /// YYYY-MM-DD in the server's time zone, which a LAN shares.
    date: String,
    rounds: i64,
    secs: i64,
    players: i64,
    kills: i64,
}

struct MapRow {
    map: String,
    rounds: i64,
    secs: i64,
    /// Players summed over rounds.
    players: i64,
    kills: i64,
    last: i64,
}

struct Record {
    label: &'static str,
    player: i64,
    name: String,
    round: i64,
    value: String,
}

/// The best single-round value of something: label, SQL expression, the
/// shots a round needs to count, and how to show it.
type RecordKind = (&'static str, &'static str, i64, fn(f64) -> String);

const RECORDS: [RecordKind; 5] = [
    ("Most kills", "mp.kills", 0, |v| format!("{v:.0}")),
    ("Most headshots", "mp.headshots", 0, |v| format!("{v:.0}")),
    ("Best accuracy", "1.0 * mp.hits / mp.shots", MIN_ROUND_SHOTS, |v| format!("{:.0}%", v * 100.0)),
    ("Biggest rating gain", "mp.rating_after - mp.rating_before", 0, |v| format!("+{v:.0}")),
    ("Most deaths", "mp.deaths", 0, |v| format!("{v:.0}")),
];

pub(super) fn overview(c: &Connection) -> rusqlite::Result<Overview> {
    let (rounds, secs) =
        c.query_row("SELECT count(*), coalesce(sum(ended_at - started_at), 0) FROM matches", [], |r| {
            Ok((r.get(0)?, r.get(1)?))
        })?;
    let players = totals_by(c, "p.id", "p.name", "", [])?;

    let mut stmt = c.prepare(&format!(
        "WITH d AS (SELECT id, date(ended_at, 'unixepoch', 'localtime') AS day FROM matches)
         SELECT d.day, count(*), sum(m.ended_at - m.started_at), sum(s.kills),
                (SELECT count(DISTINCT mp.player_id) FROM match_players mp JOIN d d2 ON d2.id = mp.match_id
                 WHERE d2.day = d.day)
         FROM d JOIN matches m ON m.id = d.id {ROUND_SUMS} GROUP BY d.day ORDER BY d.day DESC LIMIT ?"
    ))?;
    let days = stmt
        .query_map([DAYS], |r| {
            Ok(Day { date: r.get(0)?, rounds: r.get(1)?, secs: r.get(2)?, kills: r.get(3)?, players: r.get(4)? })
        })?
        .collect::<rusqlite::Result<_>>()?;

    let mut stmt = c.prepare(&format!(
        "SELECT m.map, count(*), sum(m.ended_at - m.started_at), sum(s.players), sum(s.kills), max(m.ended_at)
         FROM matches m {ROUND_SUMS} GROUP BY m.map ORDER BY count(*) DESC, m.map"
    ))?;
    let maps = stmt
        .query_map([], |r| {
            Ok(MapRow {
                map: r.get(0)?,
                rounds: r.get(1)?,
                secs: r.get(2)?,
                players: r.get(3)?,
                kills: r.get(4)?,
                last: r.get(5)?,
            })
        })?
        .collect::<rusqlite::Result<_>>()?;

    let mut records = Vec::new();
    for (label, expr, min_shots, show) in RECORDS {
        let sql = format!(
            "SELECT p.id, p.name, mp.match_id, {expr} AS v FROM match_players mp JOIN players p ON p.id = mp.player_id
             WHERE mp.shots >= ? AND v > 0 ORDER BY v DESC, mp.match_id LIMIT 1"
        );
        let found = c
            .query_row(&sql, [min_shots], |r| {
                Ok(Record { label, player: r.get(0)?, name: r.get(1)?, round: r.get(2)?, value: show(r.get(3)?) })
            })
            .optional()?;
        records.extend(found);
    }
    Ok(Overview { rounds, secs, players, days, maps, records })
}

/// Who leads each category: name, how to rank a player (None leaves them
/// out), and how to show the number.
type Leader = (&'static str, fn(&Totals) -> Option<f64>, fn(f64) -> String);

const LEADERS: [Leader; 7] = [
    ("Win rate", |t| (t.rounds >= MIN_ROUNDS).then(|| t.rate(t.wins)), |v| format!("{:.0}%", v * 100.0)),
    ("K/D", |t| (t.rounds >= MIN_ROUNDS).then(|| t.kills as f64 / t.deaths.max(1) as f64), |v| format!("{v:.2}")),
    ("Kills per round", |t| (t.rounds >= MIN_ROUNDS).then(|| t.rate(t.kills)), |v| format!("{v:.1}")),
    (
        "Accuracy",
        |t| (t.shots >= MIN_SHOTS).then(|| t.hits as f64 / t.shots as f64),
        |v| format!("{:.0}%", v * 100.0),
    ),
    (
        "Headshots per hit",
        |t| (t.shots >= MIN_SHOTS && t.hits > 0).then(|| t.headshots as f64 / t.hits as f64),
        |v| format!("{:.0}%", v * 100.0),
    ),
    ("Rounds played", |t| Some(t.rounds as f64), |v| format!("{v:.0}")),
    ("Time in rounds", |t| Some(t.secs as f64), |v| duration(v as i64)),
];

pub(super) fn overview_html(o: &Overview) -> String {
    let mut h = String::from("<h1>Stats</h1>");
    if o.rounds == 0 {
        h.push_str("<p class=\"muted\">No rounds finished yet.</p>");
        return h;
    }
    let slots: i64 = o.players.iter().map(|t| t.rounds).sum();
    let sum = |f: fn(&Totals) -> i64| o.players.iter().map(f).sum::<i64>();
    let (kills, shots, hits, headshots) = (sum(|t| t.kills), sum(|t| t.shots), sum(|t| t.hits), sum(|t| t.headshots));
    let _ = write!(
        h,
        r#"<dl class="stats">
<div><dt>Rounds</dt><dd>{}</dd></div>
<div><dt>Players</dt><dd>{}</dd></div>
<div><dt>Time in rounds</dt><dd>{}</dd></div>
<div><dt>Average round</dt><dd>{}</dd></div>
<div><dt>Players per round</dt><dd>{:.1}</dd></div>
<div><dt>Kills</dt><dd>{kills}</dd></div>
<div><dt>Accuracy</dt><dd>{}</dd></div>
<div><dt>Headshots per hit</dt><dd>{}</dd></div>
</dl>
<p class="hint">Bots aren't counted. Accuracy counts hitscan shots only, not rockets or grenades.</p>"#,
        o.rounds,
        o.players.len(),
        duration(o.secs),
        duration(o.secs / o.rounds),
        slots as f64 / o.rounds as f64,
        pct(hits, shots),
        pct(headshots, hits),
    );

    h.push_str("<h2>Rounds by day</h2>");
    let bars: Vec<_> = o
        .days
        .iter()
        .rev()
        .map(|d| (d.date[5..].to_string(), d.rounds, format!("{}: {} {}", d.date, d.rounds, plural(d.rounds, "round"))))
        .collect();
    h.push_str(&columns(&format!("Rounds on each of the last {} days with rounds", bars.len()), &bars));
    h.push_str(
        "<div class=\"scroll\"><table><thead><tr><th>Day</th><th class=n>Rounds</th><th class=n>Players</th>\
         <th class=n>Kills</th><th class=n>Time in rounds</th></tr></thead><tbody>",
    );
    for d in &o.days {
        let _ = write!(
            h,
            "<tr><td>{}</td><td class=n>{}</td><td class=n>{}</td><td class=n>{}</td><td class=n>{}</td></tr>",
            esc(&d.date),
            d.rounds,
            d.players,
            d.kills,
            duration(d.secs),
        );
    }
    h.push_str("</tbody></table></div>");

    h.push_str(
        "<h2>Maps</h2><div class=\"scroll\"><table><thead><tr><th>Map</th><th class=n>Rounds</th><th class=n>Share</th>\
         <th class=n>Average round</th><th class=n>Players per round</th><th class=n>Kills per minute</th>\
         <th>Last played</th></tr></thead><tbody>",
    );
    for m in &o.maps {
        let _ = write!(
            h,
            "<tr><td>{}</td><td class=n>{}</td><td class=n>{}</td><td class=n>{}</td><td class=n>{:.1}</td>\
             <td class=n>{:.1}</td><td>{}</td></tr>",
            esc(&m.map),
            m.rounds,
            pct(m.rounds, o.rounds),
            duration(m.secs / m.rounds),
            m.players as f64 / m.rounds as f64,
            m.kills as f64 * 60.0 / m.secs.max(1) as f64,
            time_html(m.last),
        );
    }
    h.push_str("</tbody></table></div>");

    let _ = write!(
        h,
        "<h2>Leaders</h2><p class=\"hint\">Rates need {MIN_ROUNDS} rounds; accuracy and headshots need \
         {MIN_SHOTS} shots.</p><div class=\"scroll\"><table><thead><tr><th>Category</th><th>First</th>\
         <th>Second</th><th>Third</th></tr></thead><tbody>"
    );
    for (category, rank, show) in LEADERS {
        let mut ranked: Vec<_> = o.players.iter().filter_map(|t| Some((rank(t)?, t))).collect();
        ranked.sort_by(|a, b| b.0.total_cmp(&a.0).then_with(|| a.1.key.cmp(&b.1.key)));
        let _ = write!(h, "<tr><th scope=row>{category}</th>");
        if ranked.is_empty() {
            h.push_str("<td colspan=3 class=\"muted\">Nobody yet</td>");
        }
        for (i, (v, t)) in ranked.iter().take(3).enumerate() {
            let span = if i + 1 == ranked.len().min(3) { 3 - i } else { 1 };
            let colspan = if span > 1 { format!(" colspan={span}") } else { String::new() };
            let _ = write!(h, "<td{colspan}>{} <span class=\"muted\">{}</span></td>", player_link(t.player, &t.key), show(*v));
        }
        h.push_str("</tr>");
    }
    h.push_str("</tbody></table></div>");

    if !o.records.is_empty() {
        let _ = write!(
            h,
            "<h2>Records</h2><p class=\"hint\">The best single rounds. Accuracy needs {MIN_ROUND_SHOTS} shots.</p>\
             <div class=\"scroll\"><table><thead><tr><th>Record</th><th>Player</th><th class=n>Value</th>\
             <th class=n>Round</th></tr></thead><tbody>"
        );
        for r in &o.records {
            let _ = write!(
                h,
                r#"<tr><th scope=row>{}</th><td>{}</td><td class=n>{}</td><td class=n><a href="/matches/{3}">{3}</a></td></tr>"#,
                r.label,
                player_link(r.player, &r.name),
                r.value,
                r.round,
            );
        }
        h.push_str("</tbody></table></div>");
    }
    h
}

pub(super) async fn stats(State(s): State<Shared>) -> Response {
    match query(&s, overview).await {
        Ok(o) => page("Stats", &overview_html(&o)).into_response(),
        Err(e) => *e,
    }
}

/// A round and the rating before and after it.
type RatingChange = (i64, f64, f64);

pub(super) struct PlayerStats {
    totals: Totals,
    /// Per mode, oldest first.
    ratings: Vec<(String, Vec<RatingChange>)>,
    maps: Vec<Totals>,
    /// Other players (row and name) by rounds together, with how often this
    /// player finished ahead of and behind them.
    rivals: Vec<(i64, String, i64, i64, i64)>,
}

pub(super) fn player_stats(c: &Connection, id: i64) -> rusqlite::Result<Option<PlayerStats>> {
    let Some(totals) = totals_by(c, "p.id", "p.name", "WHERE mp.player_id = ?", [id])?.pop() else { return Ok(None) };
    let mut stmt = c.prepare(
        "SELECT m.mode, m.id, mp.rating_before, mp.rating_after
         FROM match_players mp JOIN matches m ON m.id = mp.match_id WHERE mp.player_id = ? ORDER BY m.mode, m.id",
    )?;
    let mut ratings: Vec<(String, Vec<_>)> = Vec::new();
    let mut rows = stmt.query([id])?;
    while let Some(r) = rows.next()? {
        let mode: String = r.get(0)?;
        if ratings.last().is_none_or(|(m, _)| *m != mode) {
            ratings.push((mode, Vec::new()));
        }
        ratings.last_mut().unwrap().1.push((r.get(1)?, r.get(2)?, r.get(3)?));
    }
    let maps = totals_by(c, "m.map", "m.map", "WHERE mp.player_id = ?", [id])?;
    let mut stmt = c.prepare(
        "SELECT p.id, p.name, count(*), sum(me.score > them.score), sum(me.score < them.score)
         FROM match_players me
         JOIN match_players them ON them.match_id = me.match_id AND them.player_id != me.player_id
         JOIN players p ON p.id = them.player_id
         WHERE me.player_id = ? GROUP BY them.player_id ORDER BY count(*) DESC, p.name LIMIT 10",
    )?;
    let rivals =
        stmt.query_map([id], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?)))?.collect::<rusqlite::Result<_>>()?;
    Ok(Some(PlayerStats { totals, ratings, maps, rivals }))
}

/// The tiles, rating charts, maps and rivals. The page puts the ratings table
/// and recent rounds around them.
pub(super) fn player_html(p: &PlayerStats) -> (String, String) {
    let t = &p.totals;
    let peak = p.ratings.iter().flat_map(|(_, rs)| rs.iter().map(|r| r.2)).fold(f64::MIN, f64::max);
    let tiles = format!(
        r#"<dl class="stats">
<div><dt>Rounds</dt><dd>{}</dd></div>
<div><dt>Wins</dt><dd>{} ({})</dd></div>
<div><dt>K/D</dt><dd>{}</dd></div>
<div><dt>Kills per round</dt><dd>{:.1}</dd></div>
<div><dt>Accuracy</dt><dd>{}</dd></div>
<div><dt>Headshots per hit</dt><dd>{}</dd></div>
<div><dt>Time in rounds</dt><dd>{}</dd></div>
<div><dt>Peak rating</dt><dd>{peak:.0}</dd></div>
</dl>"#,
        t.rounds,
        t.wins,
        pct(t.wins, t.rounds),
        kd(t.kills, t.deaths),
        t.rate(t.kills),
        pct(t.hits, t.shots),
        pct(t.headshots, t.hits),
        duration(t.secs),
    );

    let mut h = String::new();
    for (mode, rounds) in &p.ratings {
        let _ = write!(h, "<h2>Rating in {}</h2>", esc(mode));
        let mut points = vec![(rounds[0].1, format!("Before round {}: {:.0}", rounds[0].0, rounds[0].1))];
        points.extend(rounds.iter().map(|&(id, before, after)| {
            (after, format!("After round {id}: {after:.0} ({:+.0})", (after - before).round()))
        }));
        let label = format!("{mode} rating over {} {}", rounds.len(), plural(rounds.len() as i64, "round"));
        h.push_str(&line(&label, &points));
    }

    h.push_str(
        "<h2>Maps</h2><div class=\"scroll\"><table><thead><tr><th>Map</th><th class=n>Rounds</th><th class=n>Wins</th>\
         <th class=n>K/D</th><th class=n>Kills per round</th><th class=n>Accuracy</th></tr></thead><tbody>",
    );
    for m in &p.maps {
        let _ = write!(
            h,
            "<tr><td>{}</td><td class=n>{}</td><td class=n>{}</td><td class=n>{}</td><td class=n>{:.1}</td>\
             <td class=n>{}</td></tr>",
            esc(&m.key),
            m.rounds,
            m.wins,
            kd(m.kills, m.deaths),
            m.rate(m.kills),
            pct(m.hits, m.shots),
        );
    }
    h.push_str("</tbody></table></div>");

    if !p.rivals.is_empty() {
        h.push_str(
            "<h2>Rivals</h2><p class=\"hint\">Who they've played most, and who finished with the higher score.</p>\
             <div class=\"scroll\"><table><thead><tr><th>Player</th><th class=n>Rounds together</th>\
             <th class=n>Finished ahead</th><th class=n>Finished behind</th></tr></thead><tbody>",
        );
        for (player, name, together, ahead, behind) in &p.rivals {
            let _ = write!(
                h,
                "<tr><td>{}</td><td class=n>{together}</td><td class=n>{ahead}</td><td class=n>{behind}</td></tr>",
                player_link(*player, name)
            );
        }
        h.push_str("</tbody></table></div>");
    }
    (tiles, h)
}

pub(super) fn player_link(player: i64, name: &str) -> String {
    format!(r#"<a href="/players/{player}">{}</a>"#, esc(name))
}

fn plural(n: i64, word: &str) -> String {
    if n == 1 { word.into() } else { format!("{word}s") }
}

// Chart geometry, in SVG user units, which are pixels at full width.
const WIDTH: f64 = 720.0;
const HEIGHT: f64 = 220.0;
const LEFT: f64 = 52.0;
const RIGHT: f64 = 16.0;
const TOP: f64 = 24.0;
const BOTTOM: f64 = 28.0;

/// Gridline values from `lo` to `hi`: about four whole-number steps of 1, 2,
/// 2.5 or 5 times a power of ten. Returns (first, last, step).
fn ticks(lo: f64, hi: f64) -> (f64, f64, f64) {
    let raw = (hi - lo).max(1.0) / 4.0;
    let mag = 10f64.powf(raw.log10().floor());
    let step = [1.0, 2.0, 2.5, 5.0, 10.0].iter().map(|m| m * mag).find(|&s| s >= raw).unwrap_or(raw).max(1.0).round();
    let first = (lo / step).floor() * step;
    let last = ((hi / step).ceil() * step).max(first + step);
    (first, last, step)
}

/// The SVG's opening tag, plus gridlines and their labels. Returns the
/// function from a value to its y.
fn frame(h: &mut String, label: &str, lo: f64, hi: f64) -> impl Fn(f64) -> f64 + use<> {
    let (first, last, step) = ticks(lo, hi);
    let y = move |v: f64| TOP + (last - v) / (last - first) * (HEIGHT - TOP - BOTTOM);
    let _ = write!(h, r#"<div class="scroll"><svg class="chart" viewBox="0 0 {WIDTH} {HEIGHT}" role="img" aria-label="{}">"#, esc(label));
    let (right, text_x) = (WIDTH - RIGHT, LEFT - 8.0);
    let mut v = first;
    while v <= last + 1e-9 {
        let (line_y, text_y) = (y(v), y(v) + 4.0);
        let _ = write!(
            h,
            r#"<line class="grid" x1="{LEFT}" x2="{right}" y1="{line_y:.1}" y2="{line_y:.1}"/><text x="{text_x}" y="{text_y:.1}" text-anchor="end">{v:.0}</text>"#,
        );
        v += step;
    }
    y
}

/// A column per day from a zero baseline, oldest on the left. Each is
/// (x label, value, hover text). The tallest is labelled with its value.
fn columns(label: &str, bars: &[(String, i64, String)]) -> String {
    let mut h = String::new();
    let max = bars.iter().map(|b| b.1).max().unwrap_or(0);
    let y = frame(&mut h, label, 0.0, max as f64);
    let slot = (WIDTH - LEFT - RIGHT) / bars.len().max(1) as f64;
    let width = (slot - 2.0).min(24.0);
    let every = bars.len().div_ceil(8);
    let tallest = bars.iter().position(|b| b.1 == max);
    for (i, (day, n, title)) in bars.iter().enumerate() {
        let left = LEFT + slot * i as f64;
        let mid = left + slot / 2.0;
        let (x, top, base) = (mid - width / 2.0, y(*n as f64), y(0.0));
        let r = 4f64.min(base - top).min(width / 2.0);
        let _ = write!(
            h,
            r#"<g><title>{}</title><rect class="hit" x="{left:.1}" y="{TOP}" width="{slot:.1}" height="{:.1}"/><path class="bar" d="M{x:.1},{base:.1}V{:.1}Q{x:.1},{top:.1} {:.1},{top:.1}H{:.1}Q{:.1},{top:.1} {:.1},{:.1}V{base:.1}Z"/>"#,
            esc(title),
            HEIGHT - TOP - BOTTOM,
            top + r,
            x + r,
            x + width - r,
            x + width,
            x + width,
            top + r,
        );
        if (bars.len() - 1 - i).is_multiple_of(every) {
            let _ = write!(h, r#"<text x="{mid:.1}" y="{:.1}" text-anchor="middle">{}</text>"#, HEIGHT - 8.0, esc(day));
        }
        if Some(i) == tallest {
            let _ = write!(h, r#"<text class="value" x="{mid:.1}" y="{:.1}" text-anchor="middle">{n}</text>"#, top - 6.0);
        }
        h.push_str("</g>");
    }
    h.push_str("</svg></div>");
    h
}

/// A line through evenly spaced `points` (value, hover text), with a dot and
/// the value at its end.
fn line(label: &str, points: &[(f64, String)]) -> String {
    let mut h = String::new();
    let lo = points.iter().map(|p| p.0).fold(f64::MAX, f64::min);
    let hi = points.iter().map(|p| p.0).fold(f64::MIN, f64::max);
    let y = frame(&mut h, label, lo, hi);
    let gap = (WIDTH - LEFT - RIGHT) / (points.len() - 1).max(1) as f64;
    let x = |i: usize| LEFT + gap * i as f64;
    for (i, (_, title)) in points.iter().enumerate() {
        let left = (x(i) - gap / 2.0).max(LEFT);
        let right = (x(i) + gap / 2.0).min(WIDTH - RIGHT);
        let _ = write!(
            h,
            r#"<rect class="hit" x="{left:.1}" y="{TOP}" width="{:.1}" height="{:.1}"><title>{}</title></rect>"#,
            right - left,
            HEIGHT - TOP - BOTTOM,
            esc(title),
        );
    }
    h.push_str(r#"<polyline class="line" points=""#);
    for (i, (v, _)) in points.iter().enumerate() {
        let _ = write!(h, "{:.1},{:.1} ", x(i), y(*v));
    }
    let (end, last) = (x(points.len() - 1), points[points.len() - 1].0);
    let _ = write!(
        h,
        r#""/><circle class="dot" cx="{end:.1}" cy="{:.1}" r="4"/><text class="value" x="{:.1}" y="{:.1}" text-anchor="end">{last:.0}</text></svg></div>"#,
        y(last),
        end - 8.0,
        y(last) - 10.0,
    );
    h
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::persist::tests::{uuid, TempDb};
    use crate::persist::{open_db, save_round, RoundPlayer, RoundRecord};

    fn player(name: &str, kills: u16, deaths: u16, shots: u16, hits: u16, headshots: u16) -> RoundPlayer {
        let uuid = Some(uuid(name.as_bytes()[0]));
        RoundPlayer { uuid, name: name.into(), team: None, kills, deaths, score: kills as i16, shots, hits, headshots }
    }

    fn round(map: &str, ended_at: i64, winner: &str, players: Vec<RoundPlayer>) -> RoundRecord {
        RoundRecord {
            map: map.into(),
            mode: "free-for-all".into(),
            started_at: ended_at - 300,
            ended_at,
            winner: Some(winner.into()),
            winning_team: None,
            players,
        }
    }

    #[test]
    fn ticks_are_whole_round_numbers() {
        assert_eq!(ticks(0.0, 0.0), (0.0, 1.0, 1.0));
        assert_eq!(ticks(0.0, 7.0), (0.0, 8.0, 2.0));
        assert_eq!(ticks(983.0, 1041.0), (980.0, 1060.0, 20.0));
        assert_eq!(ticks(1000.0, 1000.4), (1000.0, 1001.0, 1.0));
    }

    #[test]
    fn sums_players_maps_and_records() {
        let db = TempDb::new("stats");
        let mut c = open_db(&db.0).unwrap();
        let day = 1_800_000_000;
        save_round(&mut c, &round("arena", day, "ada", vec![player("ada", 10, 2, 40, 20, 5), player("bob", 2, 10, 30, 6, 0)]), day)
            .unwrap();
        save_round(&mut c, &round("arena", day + 600, "bob", vec![player("ada", 3, 4, 0, 0, 0), player("bob", 4, 3, 10, 4, 1)]), day)
            .unwrap();
        save_round(&mut c, &round("vale", day + 1200, "ada", vec![player("ada", 5, 0, 20, 10, 2)]), day).unwrap();

        let o = overview(&c).unwrap();
        assert_eq!((o.rounds, o.secs, o.players.len()), (3, 900, 2));
        let ada = &o.players[0];
        assert_eq!((ada.key.as_str(), ada.rounds, ada.wins, ada.kills, ada.shots, ada.hits), ("ada", 3, 2, 18, 60, 30));
        assert_eq!(o.days.iter().map(|d| d.rounds).sum::<i64>(), 3);
        assert_eq!(o.maps.iter().map(|m| (m.map.as_str(), m.rounds, m.players, m.kills)).collect::<Vec<_>>(), [
            ("arena", 2, 4, 19),
            ("vale", 1, 1, 5)
        ]);
        let record = |label| o.records.iter().find(|r| r.label == label).map(|r| (r.name.as_str(), r.round, r.value.as_str()));
        assert_eq!(record("Most kills"), Some(("ada", 1, "10")));
        assert_eq!(record("Best accuracy"), Some(("ada", 1, "50%")));
        let html = overview_html(&o);
        assert!(html.contains("<dd>40%</dd>") && html.contains("<svg class=\"chart\""), "{html}");

        let p = player_stats(&c, 1).unwrap().unwrap();
        assert_eq!(p.totals, o.players[0]);
        assert_eq!(p.ratings.len(), 1);
        assert_eq!(p.ratings[0].1.len(), 3);
        assert_eq!(p.maps.iter().map(|m| (m.key.as_str(), m.rounds)).collect::<Vec<_>>(), [("arena", 2), ("vale", 1)]);
        assert_eq!(p.rivals, [(2, "bob".to_string(), 2, 1, 1)]);
        assert!(player_stats(&c, 99).unwrap().is_none());
    }
}
