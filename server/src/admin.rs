//! Web admin on its own thread and tokio runtime. Shows live server status,
//! with buttons to kick players, end the round, or start a new one on another
//! map with other weapons, plus the leaderboard and round history from the
//! database.
//!
//! The game loop stays synchronous. It publishes a `Status` through a watch
//! channel a few times a second and drains `Command`s each tick, answering
//! each one once it's applied. Database pages open their own read-only
//! connection; WAL mode lets them read while the persist thread writes.
//!
//! There's no login. Bind it to loopback (the default) or a trusted LAN.
//! POSTs must carry the `HX-Request` header, which a cross-site form can't
//! set, so another web page can't make your browser kick players.

use std::collections::HashMap;
use std::fmt::Write as _;
use std::io;
use std::net::{SocketAddr, TcpListener};
use std::path::PathBuf;
use std::sync::mpsc;
use std::sync::Arc;
use std::time::{Duration, Instant};

use axum::extract::{Form, Path, Query, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{get, post};
use axum::Router;
use rusqlite::{params, Connection, OpenFlags, OptionalExtension};
use tokio::sync::{oneshot, watch};

use crate::map::{valid_map_name, Map};
use crate::persist::Ban;
use crate::protocol::Weapon;

const HTMX: &[u8] = include_bytes!("../admin/htmx.min.js");
const PAGE_SIZE: i64 = 25;
/// How long a POST waits for the game loop to apply its command.
const COMMAND_TIMEOUT: Duration = Duration::from_secs(2);

#[derive(Debug, Clone, Default)]
pub struct Status {
    pub map: String,
    pub mode: String,
    /// The weapons in play.
    pub weapons: Vec<Weapon>,
    /// The winner's name during intermission, or None for a draw.
    pub intermission: Option<Option<String>>,
    pub secs_left: u32,
    pub score_limit: i16,
    pub players: Vec<PlayerStatus>,
    pub bans: Vec<Ban>,
}

#[derive(Debug, Clone)]
pub struct PlayerStatus {
    pub id: u8,
    pub name: String,
    pub score: i16,
    pub kills: u16,
    pub deaths: u16,
    pub rating: Option<f64>,
    /// 0x00RRGGBB.
    pub colour: u32,
    pub ping_ms: u32,
    pub addr: String,
    pub alive: bool,
    pub health: u8,
    /// Set for bots: the skill they're playing at.
    pub bot_skill: Option<u8>,
}

#[derive(Debug)]
pub enum Action {
    Kick(u8),
    /// Bans a connected player's name, and their IP unless it's loopback.
    Ban { player_id: u8, reason: String },
    BanName { name: String, reason: String },
    Unban { name: String },
    EndRound,
    /// Starts a new round now on `map`, with `weapons` (at least one) in play.
    NewRound { map: Arc<Map>, weapons: Vec<Weapon> },
}

/// An action plus where to send the outcome: Ok or Err with a message for
/// the admin.
pub struct Command {
    pub action: Action,
    pub reply: oneshot::Sender<Result<String, String>>,
}

/// The game loop's end of the admin channels.
pub struct Link {
    status: watch::Sender<Status>,
    commands: mpsc::Receiver<Command>,
}

impl Link {
    pub fn publish(&self, status: Status) {
        self.status.send_replace(status);
    }

    pub fn try_recv(&self) -> Option<Command> {
        self.commands.try_recv().ok()
    }
}

struct AppState {
    status: watch::Receiver<Status>,
    commands: mpsc::Sender<Command>,
    db: Option<PathBuf>,
    /// Where the new-round form finds maps.
    maps: PathBuf,
    started: Instant,
}

type Shared = Arc<AppState>;

/// Binds the admin address and starts serving on a new thread. Binding
/// happens here so a bad address fails at startup. The new-round form lists
/// the `.map` files in `maps`.
pub fn start(addr: &str, db: Option<PathBuf>, maps: PathBuf) -> io::Result<(SocketAddr, Link)> {
    let listener = TcpListener::bind(addr)?;
    listener.set_nonblocking(true)?;
    let local = listener.local_addr()?;
    let (status_tx, status_rx) = watch::channel(Status::default());
    let (cmd_tx, cmd_rx) = mpsc::channel();
    let state = Arc::new(AppState { status: status_rx, commands: cmd_tx, db, maps, started: Instant::now() });
    let runtime = tokio::runtime::Builder::new_current_thread().enable_io().enable_time().build()?;
    std::thread::Builder::new().name("admin".into()).spawn(move || {
        runtime.block_on(async move {
            let listener = tokio::net::TcpListener::from_std(listener).expect("admin listener");
            if let Err(e) = axum::serve(listener, router(state)).await {
                eprintln!("admin: server stopped: {e}");
            }
        })
    })?;
    Ok((local, Link { status: status_tx, commands: cmd_rx }))
}

fn router(state: Shared) -> Router {
    Router::new()
        .route("/", get(index))
        .route("/live", get(live))
        .route("/kick/{id}", post(kick))
        .route("/end-round", post(end_round))
        .route("/new-round", post(new_round))
        .route("/ban/{id}", post(ban))
        .route("/bans", get(bans).post(ban_name))
        .route("/unban/{name}", post(unban))
        .route("/leaderboard", get(leaderboard))
        .route("/matches", get(matches))
        .route("/matches/{id}", get(match_detail))
        .route("/players/{name}", get(player))
        .route("/htmx.min.js", get(htmx))
        .with_state(state)
}

async fn htmx() -> impl IntoResponse {
    ([(header::CONTENT_TYPE, "text/javascript"), (header::CACHE_CONTROL, "max-age=86400")], HTMX)
}

async fn index(State(s): State<Shared>) -> Html<String> {
    let maps = map_files(s.maps.clone()).await;
    let body = format!(
        r#"<div id="flash" aria-live="polite"></div>
<div id="live" hx-get="/live" hx-trigger="every 1s, refresh from:body">{}</div>
{}"#,
        live_html(&s),
        round_form(&s, &maps)
    );
    page("Live", &body)
}

async fn live(State(s): State<Shared>) -> Html<String> {
    Html(live_html(&s))
}

fn live_html(s: &AppState) -> String {
    let st = s.status.borrow().clone();
    let mut h = String::new();
    let phase = match &st.intermission {
        None => "playing".to_string(),
        Some(Some(name)) => format!("intermission, {} won", esc(name)),
        Some(None) => "intermission, draw".to_string(),
    };
    let limit = if st.score_limit > 0 { format!(" · first to {}", st.score_limit) } else { String::new() };
    let _ = write!(
        h,
        r#"<p class="summary"><b>{}</b> · {} · {} · {phase} · {} left{limit} · up {}</p>"#,
        esc(&st.map),
        esc(&st.mode),
        st.weapons.iter().map(|w| w.name()).collect::<Vec<_>>().join(", "),
        clock(st.secs_left as i64),
        clock(s.started.elapsed().as_secs() as i64),
    );
    if st.intermission.is_none() {
        h.push_str(
            r##"<p><button hx-post="/end-round" hx-target="#flash" hx-confirm="End the round now? It's scored as if time ran out.">End round</button></p>"##,
        );
    }
    if st.players.is_empty() {
        h.push_str("<p class=\"muted\">No one is playing.</p>");
        return h;
    }
    h.push_str(
        "<table><thead><tr><th>#</th><th>Player</th><th class=n>Score</th><th class=n>K</th><th class=n>D</th>\
         <th class=n>Rating</th><th class=n>Ping</th><th>Address</th><th>State</th><th></th></tr></thead><tbody>",
    );
    for p in &st.players {
        let name = if s.db.is_some() {
            format!(r#"<a href="/players/{}">{}</a>"#, url_part(&p.name), esc(&p.name))
        } else {
            esc(&p.name)
        };
        let name = format!("{}{name}", swatch(p.colour));
        let state = if p.alive { format!("{} hp", p.health) } else { "dead".into() };
        let rating = p.rating.map_or("-".into(), |r| format!("{r:.0}"));
        let addr = match p.bot_skill {
            Some(skill) => format!("bot, skill {skill}"),
            None => p.addr.clone(),
        };
        let _ = write!(
            h,
            r##"<tr><td>{}</td><td>{name}</td><td class=n>{}</td><td class=n>{}</td><td class=n>{}</td><td class=n>{rating}</td><td class=n>{} ms</td><td>{}</td><td>{state}</td><td class="actions"><button class="danger" hx-post="/kick/{}" hx-target="#flash" hx-confirm="Kick {}?">Kick</button> <button class="danger" hx-post="/ban/{}" hx-target="#flash" hx-prompt="Ban {}? Reason (optional):">Ban</button></td></tr>"##,
            p.id,
            p.score,
            p.kills,
            p.deaths,
            p.ping_ms,
            esc(&addr),
            p.id,
            esc(&p.name),
            p.id,
            esc(&p.name),
        );
    }
    h.push_str("</tbody></table>");
    h
}

/// Picks a map from the maps folder and the weapons for a new round, set to
/// the ones in play now. It sits outside the live view, whose refresh would
/// undo the admin's choices.
fn round_form(s: &AppState, maps: &[String]) -> String {
    let st = s.status.borrow().clone();
    if maps.is_empty() {
        let dir = s.maps.display().to_string();
        return format!(r#"<p class="muted round-form">No maps in {}, so there's nothing to switch to.</p>"#, esc(&dir));
    }
    let mut h = String::from(
        r##"<form class="round-form" hx-post="/new-round" hx-target="#round-flash" hx-confirm="Start a new round? A round in progress ends without being scored.">
<label>Map <select name="map" required>"##,
    );
    if !maps.contains(&st.map) {
        h.push_str(r#"<option value="">Pick a map</option>"#);
    }
    for m in maps {
        let selected = if *m == st.map { " selected" } else { "" };
        let _ = write!(h, r#"<option value="{0}"{selected}>{0}</option>"#, esc(m));
    }
    h.push_str("</select></label>\n<span class=\"weapons\" role=\"group\" aria-label=\"Weapons\">Weapons");
    for w in Weapon::ALL {
        let checked = if st.weapons.contains(&w) { " checked" } else { "" };
        let _ = write!(h, r#" <label><input type="checkbox" name="weapon" value="{0}"{checked}> {0}</label>"#, w.name());
    }
    h.push_str("</span>\n<button>Start new round</button>\n</form>\n");
    h.push_str(r#"<div id="round-flash" aria-live="polite"></div>"#);
    h
}

/// The `.map` files in the maps folder, by name and sorted. Names that can't
/// be a map's are left out, since `new_round` refuses them.
async fn map_files(dir: PathBuf) -> Vec<String> {
    let list = tokio::task::spawn_blocking(move || {
        let mut names: Vec<String> = std::fs::read_dir(dir)
            .into_iter()
            .flatten()
            .filter_map(|entry| {
                let path = entry.ok()?.path();
                if path.extension()? != "map" || !path.is_file() {
                    return None;
                }
                Some(path.file_stem()?.to_str()?.to_string())
            })
            .filter(|name| valid_map_name(name))
            .collect();
        names.sort();
        names
    });
    list.await.unwrap_or_default()
}

async fn kick(State(s): State<Shared>, headers: HeaderMap, Path(id): Path<u8>) -> Response {
    command(&s, &headers, Action::Kick(id)).await
}

async fn end_round(State(s): State<Shared>, headers: HeaderMap) -> Response {
    command(&s, &headers, Action::EndRound).await
}

/// Reads the chosen map file here, off the game loop, so a missing or broken
/// one is reported without touching the game, then hands it over with the
/// checked weapons.
async fn new_round(State(s): State<Shared>, headers: HeaderMap, Form(form): Form<Vec<(String, String)>>) -> Response {
    if !headers.contains_key("hx-request") {
        return forbidden();
    }
    let name = form.iter().find(|(k, _)| k == "map").map_or(String::new(), |(_, v)| v.clone());
    let weapons: Vec<_> =
        Weapon::ALL.into_iter().filter(|w| form.iter().any(|(k, v)| k == "weapon" && v == w.name())).collect();
    if !valid_map_name(&name) {
        return flash("error", "Pick a map.");
    }
    if weapons.is_empty() {
        return flash("error", "Pick at least one weapon.");
    }
    let path = s.maps.join(format!("{name}.map"));
    match tokio::task::spawn_blocking(move || Map::load(&path).map_err(|e| e.to_string())).await {
        Ok(Ok(map)) => command(&s, &headers, Action::NewRound { map: Arc::new(map), weapons }).await,
        Ok(Err(e)) => flash("error", &format!("Can't load {name}.map: {e}")),
        Err(e) => flash("error", &e.to_string()),
    }
}

async fn ban(State(s): State<Shared>, headers: HeaderMap, Path(id): Path<u8>) -> Response {
    // hx-prompt sends the typed reason in this header. A cancelled prompt
    // sends no request at all.
    let reason = headers.get("hx-prompt").map_or(String::new(), |v| String::from_utf8_lossy(v.as_bytes()).trim().into());
    command(&s, &headers, Action::Ban { player_id: id, reason }).await
}

async fn ban_name(State(s): State<Shared>, headers: HeaderMap, Form(form): Form<HashMap<String, String>>) -> Response {
    let field = |k: &str| form.get(k).map_or(String::new(), |v| v.trim().to_string());
    command(&s, &headers, Action::BanName { name: field("name"), reason: field("reason") }).await
}

async fn unban(State(s): State<Shared>, headers: HeaderMap, Path(name): Path<String>) -> Response {
    command(&s, &headers, Action::Unban { name }).await
}

/// The Bans page, or with `?list` just the table, for refreshes.
async fn bans(State(s): State<Shared>, Query(q): Query<HashMap<String, String>>) -> Html<String> {
    if q.contains_key("list") {
        return Html(bans_html(&s));
    }
    let note = if s.db.is_some() {
        "Bans are saved in the database."
    } else {
        "The server has no database, so these bans last until it restarts."
    };
    let body = format!(
        r##"<h1>Bans</h1>
<p class="muted">A ban blocks the name (ignoring case) and, if listed, every player from that IP address. {note}</p>
<form class="ban-form" hx-post="/bans" hx-target="#flash" hx-on::after-request="if (event.detail.successful) this.reset()">
<input name="name" placeholder="Player name" maxlength="16" required>
<input name="reason" placeholder="Reason (optional)" maxlength="200">
<button class="danger">Ban name</button>
</form>
<div id="flash" aria-live="polite"></div>
<div id="bans" hx-get="/bans?list" hx-trigger="refresh from:body">{}</div>"##,
        bans_html(&s)
    );
    page("Bans", &body)
}

fn bans_html(s: &AppState) -> String {
    let bans = s.status.borrow().bans.clone();
    if bans.is_empty() {
        return "<p class=\"muted\">No one is banned.</p>".into();
    }
    let mut h = String::from(
        "<table><thead><tr><th>Name</th><th>IP address</th><th>Reason</th><th>Since</th><th></th></tr></thead><tbody>",
    );
    for b in bans.iter().rev() {
        let _ = write!(
            h,
            r##"<tr><td>{}</td><td>{}</td><td>{}</td><td>{}</td><td><button hx-post="/unban/{}" hx-target="#flash">Unban</button></td></tr>"##,
            esc(&b.name),
            b.ip.as_deref().map_or("-".into(), esc),
            esc(&b.reason),
            time_html(b.created_at),
            url_part(&b.name),
        );
    }
    h.push_str("</tbody></table>");
    h
}

/// Hands an action to the game loop and waits for it to be applied. The reply
/// is a flash message.
async fn command(s: &AppState, headers: &HeaderMap, action: Action) -> Response {
    if !headers.contains_key("hx-request") {
        return forbidden();
    }
    let (reply, rx) = oneshot::channel();
    if s.commands.send(Command { action, reply }).is_err() {
        return (StatusCode::SERVICE_UNAVAILABLE, "game loop is not running\n").into_response();
    }
    match tokio::time::timeout(COMMAND_TIMEOUT, rx).await {
        Ok(Ok(Ok(msg))) => flash("ok", &msg),
        Ok(Ok(Err(msg))) => flash("error", &msg),
        _ => flash("error", "the game loop didn't answer"),
    }
}

/// A message for the admin. `HX-Trigger: refresh` makes the live view reload
/// at once instead of on the next poll.
fn flash(class: &str, text: &str) -> Response {
    ([("hx-trigger", "refresh")], Html(format!(r#"<p class="flash {class}">{}</p>"#, esc(text)))).into_response()
}

fn forbidden() -> Response {
    (StatusCode::FORBIDDEN, "admin actions need the HX-Request header\n").into_response()
}

async fn leaderboard(State(s): State<Shared>) -> Response {
    let rows = query(&s, |c| {
        let mut stmt = c.prepare(
            "SELECT r.mode, p.name, r.rating, r.rounds, r.wins, r.kills, r.deaths
             FROM ratings r JOIN players p ON p.id = r.player_id
             ORDER BY r.mode, r.rating DESC, p.name",
        )?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, f64>(2)?,
                r.get::<_, i64>(3)?,
                r.get::<_, i64>(4)?,
                r.get::<_, i64>(5)?,
                r.get::<_, i64>(6)?,
            ))
        })?;
        rows.collect::<rusqlite::Result<Vec<_>>>()
    })
    .await;
    let rows = match rows {
        Ok(r) => r,
        Err(e) => return *e,
    };
    let mut h = String::from("<h1>Leaderboard</h1>");
    if rows.is_empty() {
        h.push_str("<p class=\"muted\">No rounds finished yet.</p>");
    }
    let mut mode = None;
    let mut rank = 0;
    for (m, name, rating, rounds, wins, kills, deaths) in &rows {
        if mode != Some(m) {
            if mode.is_some() {
                h.push_str("</tbody></table>");
            }
            mode = Some(m);
            rank = 0;
            let _ = write!(
                h,
                "<h2>{}</h2><table><thead><tr><th class=n>#</th><th>Player</th><th class=n>Rating</th>\
                 <th class=n>Rounds</th><th class=n>Wins</th><th class=n>Kills</th><th class=n>Deaths</th>\
                 <th class=n>K/D</th></tr></thead><tbody>",
                esc(m)
            );
        }
        rank += 1;
        let _ = write!(
            h,
            r#"<tr><td class=n>{rank}</td><td><a href="/players/{}">{}</a></td><td class=n>{rating:.0}</td><td class=n>{rounds}</td><td class=n>{wins}</td><td class=n>{kills}</td><td class=n>{deaths}</td><td class=n>{}</td></tr>"#,
            url_part(name),
            esc(name),
            kd(*kills, *deaths),
        );
    }
    if mode.is_some() {
        h.push_str("</tbody></table>");
    }
    page("Leaderboard", &h).into_response()
}

struct MatchRow {
    id: i64,
    map: String,
    mode: String,
    started_at: i64,
    ended_at: i64,
    winner: Option<String>,
    players: i64,
}

const MATCH_COLUMNS: &str = "m.id, m.map, m.mode, m.started_at, m.ended_at, w.name,
    (SELECT count(*) FROM match_players mp WHERE mp.match_id = m.id)
    FROM matches m LEFT JOIN players w ON w.id = m.winner_id";

fn match_row(r: &rusqlite::Row) -> rusqlite::Result<MatchRow> {
    Ok(MatchRow {
        id: r.get(0)?,
        map: r.get(1)?,
        mode: r.get(2)?,
        started_at: r.get(3)?,
        ended_at: r.get(4)?,
        winner: r.get(5)?,
        players: r.get(6)?,
    })
}

async fn matches(State(s): State<Shared>, Query(q): Query<HashMap<String, String>>) -> Response {
    let page_no: i64 = q.get("page").and_then(|p| p.parse().ok()).filter(|&p| p >= 1).unwrap_or(1);
    let offset = (page_no - 1) * PAGE_SIZE;
    let rows = query(&s, move |c| {
        let sql = format!("SELECT {MATCH_COLUMNS} ORDER BY m.id DESC LIMIT ? OFFSET ?");
        let mut stmt = c.prepare(&sql)?;
        let rows = stmt.query_map(params![PAGE_SIZE + 1, offset], match_row)?;
        rows.collect::<rusqlite::Result<Vec<_>>>()
    })
    .await;
    let mut rows = match rows {
        Ok(r) => r,
        Err(e) => return *e,
    };
    let more = rows.len() as i64 > PAGE_SIZE;
    rows.truncate(PAGE_SIZE as usize);

    let mut h = String::from("<h1>Rounds</h1>");
    if rows.is_empty() {
        h.push_str("<p class=\"muted\">No rounds here.</p>");
    } else {
        h.push_str(
            "<table><thead><tr><th class=n>#</th><th>Ended</th><th>Map</th><th>Mode</th><th class=n>Length</th>\
             <th>Winner</th><th class=n>Players</th></tr></thead><tbody>",
        );
        for m in &rows {
            let _ = write!(
                h,
                r#"<tr><td class=n><a href="/matches/{0}">{0}</a></td><td>{1}</td><td>{2}</td><td>{3}</td><td class=n>{4}</td><td>{5}</td><td class=n>{6}</td></tr>"#,
                m.id,
                time_html(m.ended_at),
                esc(&m.map),
                esc(&m.mode),
                clock(m.ended_at - m.started_at),
                winner_html(&m.winner),
                m.players,
            );
        }
        h.push_str("</tbody></table>");
    }
    h.push_str("<p class=\"pager\">");
    if page_no > 1 {
        let _ = write!(h, r#"<a href="/matches?page={}">Newer</a> "#, page_no - 1);
    }
    if more {
        let _ = write!(h, r#"<a href="/matches?page={}">Older</a>"#, page_no + 1);
    }
    h.push_str("</p>");
    page("Rounds", &h).into_response()
}

async fn match_detail(State(s): State<Shared>, Path(id): Path<i64>) -> Response {
    let found = query(&s, move |c| {
        let sql = format!("SELECT {MATCH_COLUMNS} WHERE m.id = ?");
        let Some(m) = c.query_row(&sql, [id], match_row).optional()? else { return Ok(None) };
        let mut stmt = c.prepare(
            "SELECT p.name, mp.score, mp.kills, mp.deaths, mp.rating_before, mp.rating_after
             FROM match_players mp JOIN players p ON p.id = mp.player_id
             WHERE mp.match_id = ? ORDER BY mp.score DESC, mp.kills DESC, p.name",
        )?;
        let players = stmt
            .query_map([id], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, i64>(2)?,
                    r.get::<_, i64>(3)?,
                    r.get::<_, f64>(4)?,
                    r.get::<_, f64>(5)?,
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(Some((m, players)))
    })
    .await;
    let (m, players) = match found {
        Ok(Some(found)) => found,
        Ok(None) => return not_found(&format!("There's no round {id}.")),
        Err(e) => return *e,
    };
    let mut h = format!(
        "<h1>Round {}</h1><p class=\"summary\">{} · {} · ended {} · {} long · winner {}</p>",
        m.id,
        esc(&m.map),
        esc(&m.mode),
        time_html(m.ended_at),
        clock(m.ended_at - m.started_at),
        winner_html(&m.winner),
    );
    h.push_str(
        "<table><thead><tr><th>Player</th><th class=n>Score</th><th class=n>Kills</th><th class=n>Deaths</th>\
         <th class=n>Rating</th><th class=n>Change</th></tr></thead><tbody>",
    );
    for (name, score, kills, deaths, before, after) in &players {
        let _ = write!(
            h,
            r#"<tr><td><a href="/players/{}">{}</a></td><td class=n>{score}</td><td class=n>{kills}</td><td class=n>{deaths}</td><td class=n>{after:.0}</td><td class=n>{}</td></tr>"#,
            url_part(name),
            esc(name),
            delta_html(*before, *after),
        );
    }
    h.push_str("</tbody></table>");
    page(&format!("Round {}", m.id), &h).into_response()
}

async fn player(State(s): State<Shared>, Path(name): Path<String>) -> Response {
    let lookup = name.clone();
    let found = query(&s, move |c| {
        let Some((id, name, created, seen, colour)) = c
            .query_row("SELECT id, name, created_at, last_seen, colour FROM players WHERE name = ?", [&lookup], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, i64>(2)?,
                    r.get::<_, i64>(3)?,
                    r.get::<_, Option<u32>>(4)?,
                ))
            })
            .optional()?
        else {
            return Ok(None);
        };
        let mut stmt =
            c.prepare("SELECT mode, rating, rounds, wins, kills, deaths FROM ratings WHERE player_id = ? ORDER BY mode")?;
        let ratings = stmt
            .query_map([id], |r| {
                Ok((
                    r.get::<_, String>(0)?,
                    r.get::<_, f64>(1)?,
                    r.get::<_, i64>(2)?,
                    r.get::<_, i64>(3)?,
                    r.get::<_, i64>(4)?,
                    r.get::<_, i64>(5)?,
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let mut stmt = c.prepare(
            "SELECT m.id, m.ended_at, m.map, m.mode, mp.score, mp.kills, mp.deaths, mp.rating_before,
                    mp.rating_after, m.winner_id IS ?1
             FROM match_players mp JOIN matches m ON m.id = mp.match_id
             WHERE mp.player_id = ?1 ORDER BY m.id DESC LIMIT ?2",
        )?;
        let recent = stmt
            .query_map(params![id, PAGE_SIZE], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, i64>(1)?,
                    r.get::<_, String>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, i64>(4)?,
                    r.get::<_, i64>(5)?,
                    r.get::<_, i64>(6)?,
                    r.get::<_, f64>(7)?,
                    r.get::<_, f64>(8)?,
                    r.get::<_, bool>(9)?,
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        Ok(Some((name, created, seen, colour, ratings, recent)))
    })
    .await;
    let (name, created, seen, colour, ratings, recent) = match found {
        Ok(Some(found)) => found,
        Ok(None) => return not_found(&format!("No player is called {}.", esc(&name))),
        Err(e) => return *e,
    };
    let mut h = format!(
        "<h1>{}{}</h1><p class=\"summary\">first seen {} · last seen {}</p>",
        colour.map_or(String::new(), swatch),
        esc(&name),
        time_html(created),
        time_html(seen)
    );
    if ratings.is_empty() {
        h.push_str("<p class=\"muted\">Hasn't finished a round yet.</p>");
    } else {
        h.push_str(
            "<table><thead><tr><th>Mode</th><th class=n>Rating</th><th class=n>Rounds</th><th class=n>Wins</th>\
             <th class=n>Kills</th><th class=n>Deaths</th><th class=n>K/D</th></tr></thead><tbody>",
        );
        for (mode, rating, rounds, wins, kills, deaths) in &ratings {
            let _ = write!(
                h,
                "<tr><td>{}</td><td class=n>{rating:.0}</td><td class=n>{rounds}</td><td class=n>{wins}</td>\
                 <td class=n>{kills}</td><td class=n>{deaths}</td><td class=n>{}</td></tr>",
                esc(mode),
                kd(*kills, *deaths),
            );
        }
        h.push_str("</tbody></table>");
    }
    if !recent.is_empty() {
        h.push_str(
            "<h2>Recent rounds</h2><table><thead><tr><th class=n>#</th><th>Ended</th><th>Map</th><th>Mode</th>\
             <th class=n>Score</th><th class=n>K</th><th class=n>D</th><th class=n>Change</th><th></th></tr></thead><tbody>",
        );
        for (id, ended, map, mode, score, kills, deaths, before, after, won) in &recent {
            let _ = write!(
                h,
                r#"<tr><td class=n><a href="/matches/{id}">{id}</a></td><td>{}</td><td>{}</td><td>{}</td><td class=n>{score}</td><td class=n>{kills}</td><td class=n>{deaths}</td><td class=n>{}</td><td>{}</td></tr>"#,
                time_html(*ended),
                esc(map),
                esc(mode),
                delta_html(*before, *after),
                if *won { "won" } else { "" },
            );
        }
        h.push_str("</tbody></table>");
    }
    page(&name, &h).into_response()
}

/// Runs `f` on a fresh read-only connection on the blocking pool. Errors come
/// back as finished error pages.
async fn query<T: Send + 'static>(
    s: &AppState,
    f: impl FnOnce(&Connection) -> rusqlite::Result<T> + Send + 'static,
) -> Result<T, Box<Response>> {
    let Some(path) = s.db.clone() else {
        let body = "<h1>No database</h1><p>The server was started with <code>--no-db</code>, so nothing is saved.</p>";
        return Err(Box::new((StatusCode::NOT_FOUND, page("No database", body)).into_response()));
    };
    let result = tokio::task::spawn_blocking(move || {
        let conn = Connection::open_with_flags(&path, OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX)?;
        conn.busy_timeout(Duration::from_secs(2))?;
        f(&conn)
    })
    .await;
    match result {
        Ok(Ok(v)) => Ok(v),
        Ok(Err(e)) => Err(Box::new(server_error(&e.to_string()))),
        Err(e) => Err(Box::new(server_error(&e.to_string()))),
    }
}

fn not_found(message: &str) -> Response {
    (StatusCode::NOT_FOUND, page("Not found", &format!("<h1>Not found</h1><p>{message}</p>"))).into_response()
}

fn server_error(message: &str) -> Response {
    eprintln!("admin: {message}");
    let body = format!("<h1>Database error</h1><pre>{}</pre>", esc(message));
    (StatusCode::INTERNAL_SERVER_ERROR, page("Error", &body)).into_response()
}

fn page(title: &str, body: &str) -> Html<String> {
    Html(format!(
        r#"<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>{title} · LANsgibbing admin</title>
<style>{CSS}</style>
<script src="/htmx.min.js"></script>
</head>
<body>
<nav><b>LANsgibbing</b> <a href="/">Live</a> <a href="/leaderboard">Leaderboard</a> <a href="/matches">Rounds</a> <a href="/bans">Bans</a> <span class="muted version">{version}</span></nav>
<main>
{body}
</main>
<script>{LOCAL_TIME_JS}</script>
</body>
</html>"#,
        title = esc(title),
        version = esc(crate::VERSION),
    ))
}

const CSS: &str = "
:root { --bg: #fafaf9; --fg: #1c1917; --muted: #78716c; --line: #e7e5e4; --accent: #2563eb;
        --danger: #b91c1c; --ok: #15803d; --row: #f5f5f4; }
@media (prefers-color-scheme: dark) {
  :root { --bg: #1c1917; --fg: #e7e5e4; --muted: #a8a29e; --line: #44403c; --accent: #60a5fa;
          --danger: #f87171; --ok: #4ade80; --row: #292524; }
}
* { box-sizing: border-box; }
body { margin: 0; background: var(--bg); color: var(--fg); font: 15px/1.45 system-ui, sans-serif; }
nav { display: flex; gap: 1.2em; align-items: baseline; padding: .8em 16px; border-bottom: 1px solid var(--line); }
main { max-width: 64rem; margin: 0 auto; padding: 1em 16px 3em; overflow-x: auto; }
a { color: var(--accent); text-decoration: none; }
a:hover { text-decoration: underline; }
h1 { font-size: 1.4em; margin: .3em 0; }
h2 { font-size: 1.1em; margin: 1.4em 0 .4em; text-transform: capitalize; }
table { border-collapse: collapse; width: 100%; font-variant-numeric: tabular-nums; }
th, td { text-align: left; padding: .35em .6em; border-bottom: 1px solid var(--line); white-space: nowrap; }
th { color: var(--muted); font-weight: 600; font-size: .85em; }
tbody tr:hover { background: var(--row); }
.n { text-align: right; }
.muted, .summary { color: var(--muted); }
.up { color: var(--ok); }
.down { color: var(--danger); }
button { font: inherit; padding: .25em .8em; border: 1px solid var(--line); border-radius: 4px;
         background: var(--bg); color: var(--fg); cursor: pointer; }
button:hover { border-color: var(--fg); }
button.danger { color: var(--danger); }
.flash { padding: .4em .8em; border-radius: 4px; border: 1px solid var(--line); }
.flash.ok { color: var(--ok); }
.flash.error { color: var(--danger); }
.pager a { margin-right: 1em; }
.actions { display: flex; gap: .4em; }
.version { margin-left: auto; font-size: .85em; }
.swatch { display: inline-block; width: .8em; height: .8em; margin-right: .4em; border-radius: 2px;
          border: 1px solid var(--line); vertical-align: -.05em; }
.ban-form { display: flex; flex-wrap: wrap; gap: .5em; margin: 1em 0; }
.round-form { display: flex; flex-wrap: wrap; align-items: center; gap: .6em 1.4em; margin: 1.5em 0 .6em;
              padding-top: 1em; border-top: 1px solid var(--line); }
.round-form label, .weapons { white-space: nowrap; }
.weapons label { margin-left: .8em; }
input, select { font: inherit; padding: .25em .5em; border: 1px solid var(--line); border-radius: 4px;
                background: var(--bg); color: var(--fg); }
input[type=checkbox] { accent-color: var(--accent); vertical-align: -.1em; }
";

/// Rewrites UTC timestamps in the viewer's local time.
const LOCAL_TIME_JS: &str = "
function localTimes(root) {
  for (const t of root.querySelectorAll('time[data-unix]')) {
    t.textContent = new Date(t.dataset.unix * 1000).toLocaleString([], {dateStyle: 'medium', timeStyle: 'short'});
  }
}
localTimes(document);
document.body.addEventListener('htmx:afterSwap', e => localTimes(e.target));
";

fn esc(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        match c {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            '\'' => out.push_str("&#39;"),
            c => out.push(c),
        }
    }
    out
}

/// Percent-encodes everything but unreserved characters, for a path segment.
fn url_part(s: &str) -> String {
    let mut out = String::new();
    for b in s.bytes() {
        if b.is_ascii_alphanumeric() || b"-._~".contains(&b) {
            out.push(b as char);
        } else {
            let _ = write!(out, "%{b:02X}");
        }
    }
    out
}

/// m:ss, or h:mm:ss from an hour up.
fn clock(secs: i64) -> String {
    let secs = secs.max(0);
    let (h, m, s) = (secs / 3600, secs / 60 % 60, secs % 60);
    if h > 0 {
        format!("{h}:{m:02}:{s:02}")
    } else {
        format!("{m}:{s:02}")
    }
}

/// A small square of a 0x00RRGGBB colour, shown before a player's name.
fn swatch(colour: u32) -> String {
    format!(r#"<span class="swatch" style="background:#{:06x}"></span>"#, colour & 0xff_ffff)
}

fn kd(kills: i64, deaths: i64) -> String {
    format!("{:.2}", kills as f64 / deaths.max(1) as f64)
}

fn winner_html(winner: &Option<String>) -> String {
    match winner {
        Some(name) => format!(r#"<a href="/players/{}">{}</a>"#, url_part(name), esc(name)),
        None => "<span class=\"muted\">draw</span>".into(),
    }
}

fn delta_html(before: f64, after: f64) -> String {
    let d = (after - before).round() as i64;
    match d.signum() {
        1 => format!("<span class=\"up\">+{d}</span>"),
        -1 => format!("<span class=\"down\">{d}</span>"),
        _ => "0".into(),
    }
}

/// A UTC timestamp that the page script turns into local time.
fn time_html(unix: i64) -> String {
    format!(r#"<time data-unix="{unix}">{} UTC</time>"#, utc(unix))
}

/// "YYYY-MM-DD HH:MM" in UTC. Howard Hinnant's days-to-civil algorithm.
fn utc(unix: i64) -> String {
    let days = unix.div_euclid(86_400);
    let secs = unix.rem_euclid(86_400);
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z.rem_euclid(146_097);
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let day = doy - (153 * mp + 2) / 5 + 1;
    let month = if mp < 10 { mp + 3 } else { mp - 9 };
    let year = yoe + era * 400 + (month <= 2) as i64;
    format!("{year:04}-{month:02}-{day:02} {:02}:{:02}", secs / 3600, secs / 60 % 60)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn escapes_html_and_urls() {
        assert_eq!(esc(r#"<a href="x">'&'</a>"#), "&lt;a href=&quot;x&quot;&gt;&#39;&amp;&#39;&lt;/a&gt;");
        assert_eq!(url_part("a b/c?é"), "a%20b%2Fc%3F%C3%A9");
    }

    #[test]
    fn formats_times() {
        assert_eq!(utc(0), "1970-01-01 00:00");
        assert_eq!(utc(951_825_600), "2000-02-29 12:00");
        assert_eq!(utc(1_796_000_000), "2026-11-30 00:53");
        assert_eq!(clock(65), "1:05");
        assert_eq!(clock(3_725), "1:02:05");
        assert_eq!(clock(-3), "0:00");
    }
}
