//! Web admin on its own thread and tokio runtime. Shows live server status
//! (the round, every weapon's stats and whether it's in play, the players)
//! with buttons to kick players or end the round, a page that starts a new
//! round with another map, mode, weapons and spawn weapon, and the leaderboard,
//! round history and analytics (`stats`) from the database.
//!
//! The game loop stays synchronous. It publishes a `Status` through a watch
//! channel a few times a second and drains `Command`s each tick, answering
//! each one once it's applied. Database pages open their own read-only
//! connection; WAL mode lets them read while the persist thread writes.
//!
//! With a password, every page asks for it through HTTP Basic auth (any user
//! name). Without one, bind it to loopback (the default) or a trusted LAN.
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

use axum::extract::{Form, Path, Query, Request, State};
use axum::http::{header, HeaderMap, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{Html, IntoResponse, Response};
use axum::routing::{get, post};
use axum::Router;
use rusqlite::{params, Connection, OpenFlags, OptionalExtension};
use tokio::sync::{oneshot, watch};

use crate::map::{valid_map_name, Map};
use crate::mode::MODES;
use crate::protocol::{Weapon, MAX_BOT_SKILL, MAX_PLAYERS, TEAMS, TICK_RATE};
use crate::sim::SpawnWeapon;

mod stats;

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
    /// What players hold at every spawn this round, in the first slot and
    /// the second.
    pub spawn_weapon: SpawnWeapon,
    pub secondary: SpawnWeapon,
    /// The winner's name during intermission, or None for a draw.
    pub intermission: Option<Option<String>>,
    pub secs_left: u32,
    pub score_limit: i16,
    /// Each team's score, by team ID; empty outside team modes.
    pub team_scores: Vec<i16>,
    pub settings: Settings,
    pub players: Vec<PlayerStatus>,
}

/// What the settings page changes: the startup options that can change while
/// the server runs.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Settings {
    /// How many players bots fill the game to while a person is in.
    pub lobby: usize,
    /// The range each bot's skill is picked from.
    pub bot_skill: (u8, u8),
    /// Kills to win a round, 0 for none.
    pub score_limit: i16,
    pub time_limit_secs: u32,
    pub intermission_secs: u32,
}

/// Bounds the settings form allows for the round lengths, in seconds.
const TIME_LIMITS: (u32, u32) = (10, 24 * 3600);
const INTERMISSIONS: (u32, u32) = (1, 600);

#[derive(Debug, Clone)]
pub struct PlayerStatus {
    pub id: u8,
    pub name: String,
    pub team: Option<u8>,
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
    EndRound,
    /// Starts a new round now on `map`, in `mode` (one of `MODES`) if set,
    /// with `weapons` (at least one) in play, and `spawn` as the spawn weapon
    /// from now on if set.
    NewRound { map: Arc<Map>, mode: Option<&'static str>, weapons: Vec<Weapon>, spawn: Option<SpawnWeapon> },
    /// Applies the settings from now on, the round under way included.
    Settings(Settings),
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
    /// What every request must carry, or `None` for no login.
    password: Option<String>,
    started: Instant,
}

type Shared = Arc<AppState>;

/// Binds the admin address and starts serving on a new thread. Binding
/// happens here so a bad address fails at startup. The new-round form lists
/// the `.map` files in `maps`. With a `password`, every page asks for it.
pub fn start(addr: &str, db: Option<PathBuf>, maps: PathBuf, password: Option<String>) -> io::Result<(SocketAddr, Link)> {
    let listener = TcpListener::bind(addr)?;
    listener.set_nonblocking(true)?;
    let local = listener.local_addr()?;
    let (status_tx, status_rx) = watch::channel(Status::default());
    let (cmd_tx, cmd_rx) = mpsc::channel();
    let state = Arc::new(AppState { status: status_rx, commands: cmd_tx, db, maps, password, started: Instant::now() });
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
        .route("/round", get(round))
        .route("/new-round", post(new_round))
        .route("/settings", get(settings).post(save_settings))
        .route("/leaderboard", get(leaderboard))
        .route("/matches", get(matches))
        .route("/matches/{id}", get(match_detail))
        .route("/players/{name}", get(player))
        .route("/stats", get(stats::stats))
        .route("/htmx.min.js", get(htmx))
        .layer(middleware::from_fn_with_state(state.clone(), login))
        .with_state(state)
}

/// Turns away any request without the password in an `Authorization: Basic`
/// header. The browser asks for it once and sends it with every request after,
/// htmx's included. The user name can be anything.
async fn login(State(s): State<Shared>, req: Request, next: Next) -> Response {
    let Some(password) = &s.password else { return next.run(req).await };
    let given = req
        .headers()
        .get(header::AUTHORIZATION)
        .and_then(|v| v.to_str().ok())
        .and_then(|v| v.strip_prefix("Basic "))
        .and_then(|b64| base64_decode(b64.trim()))
        .and_then(|creds| creds.splitn(2, |&b| b == b':').nth(1).map(<[u8]>::to_vec));
    if given.is_some_and(|g| same(&g, password.as_bytes())) {
        return next.run(req).await;
    }
    (
        StatusCode::UNAUTHORIZED,
        [(header::WWW_AUTHENTICATE, r#"Basic realm="LANsgibbing admin", charset="UTF-8""#)],
        "the admin needs its password\n",
    )
        .into_response()
}

/// Compares in time that depends only on the lengths.
fn same(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).fold(0, |acc, (x, y)| acc | (x ^ y)) == 0
}

/// Standard base64 with optional padding, or `None` if it isn't valid.
fn base64_decode(s: &str) -> Option<Vec<u8>> {
    let s = s.trim_end_matches('=');
    let mut out = Vec::with_capacity(s.len() * 3 / 4);
    let (mut acc, mut bits) = (0u32, 0);
    for c in s.bytes() {
        let v = match c {
            b'A'..=b'Z' => c - b'A',
            b'a'..=b'z' => c - b'a' + 26,
            b'0'..=b'9' => c - b'0' + 52,
            b'+' => 62,
            b'/' => 63,
            _ => return None,
        };
        acc = acc << 6 | v as u32;
        bits += 6;
        if bits >= 8 {
            bits -= 8;
            out.push((acc >> bits) as u8);
        }
    }
    Some(out)
}

/// A password for when none is given: twelve letters and digits, with no
/// look-alikes (0/o, 1/l/i), in groups of four. The randomness comes from
/// `RandomState`, whose keys the OS supplies.
pub fn generate_password() -> String {
    use std::hash::{BuildHasher, RandomState};
    const CHARS: &[u8] = b"abcdefghjkmnpqrstuvwxyz23456789";
    let keys = RandomState::new();
    let mut out = String::new();
    for i in 0..12 {
        if i > 0 && i % 4 == 0 {
            out.push('-');
        }
        out.push(CHARS[(keys.hash_one(i) % CHARS.len() as u64) as usize] as char);
    }
    out
}

async fn htmx() -> impl IntoResponse {
    ([(header::CONTENT_TYPE, "text/javascript"), (header::CACHE_CONTROL, "max-age=86400")], HTMX)
}

async fn index(State(s): State<Shared>) -> Html<String> {
    // Polling pauses while focus is inside the live view, so a keyboard user's
    // place on a Kick button isn't swapped away under them.
    let body = format!(
        r#"<h1><span class="pulse" aria-hidden="true"></span>Live</h1>
<div id="flash" aria-live="polite"></div>
<div id="live" hx-get="/live" hx-trigger="every 1s [!document.activeElement.closest('#live')], refresh from:body">{}</div>"#,
        live_html(&s)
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
        None => "Playing".to_string(),
        Some(Some(name)) => format!("Intermission, {} won", esc(name)),
        Some(None) => "Intermission, draw".to_string(),
    };
    let limit = if st.score_limit > 0 { format!("First to {}", st.score_limit) } else { "None".into() };
    let spawn = |w| match w {
        SpawnWeapon::Random => r#"<span class="badge on">Random</span>"#,
        SpawnWeapon::Fixed(w) => w.name(),
        SpawnWeapon::Nothing => "None",
    };
    let (primary, secondary) = (spawn(st.spawn_weapon), spawn(st.secondary));
    let bots = st.players.iter().filter(|p| p.bot_skill.is_some()).count();
    let people = st.players.len() - bots;
    let lobby = match st.settings.lobby {
        0 => "Off".to_string(),
        n => format!("Fill to {n}, skill {}", skill_range(st.settings.bot_skill)),
    };
    let teams: String = st
        .team_scores
        .iter()
        .enumerate()
        .map(|(t, score)| format!(r#"<div><dt>{}{} team</dt><dd>{score}</dd></div>"#, swatch(TEAMS[t].1), TEAMS[t].0))
        .collect();
    let _ = write!(
        h,
        r#"<dl class="stats">
<div><dt>Map</dt><dd>{}</dd></div>
<div><dt>Mode</dt><dd>{}</dd></div>
<div><dt>Phase</dt><dd>{phase}</dd></div>
<div><dt>Time left</dt><dd>{}</dd></div>
<div><dt>Score limit</dt><dd>{limit}</dd></div>
{teams}
<div><dt>Primary weapon</dt><dd>{primary}</dd></div>
<div><dt>Secondary weapon</dt><dd>{secondary}</dd></div>
<div><dt>Players</dt><dd>{people} + {bots} {}</dd></div>
<div><dt>Bots</dt><dd>{lobby}</dd></div>
<div><dt>Uptime</dt><dd>{}</dd></div>
</dl>"#,
        esc(&st.map),
        esc(&st.mode),
        clock(st.secs_left as i64),
        if bots == 1 { "bot" } else { "bots" },
        clock(s.started.elapsed().as_secs() as i64),
    );
    if st.intermission.is_none() {
        h.push_str(
            r##"<p class="toolbar"><button class="danger" hx-post="/end-round" hx-target="#flash" hx-confirm="End the round now? It's scored as if time ran out.">End round</button> <a class="button" href="/round">New round…</a> <a class="button" href="/settings">Settings…</a></p>"##,
        );
    } else {
        h.push_str(
            r#"<p class="toolbar"><a class="button" href="/round">New round…</a> <a class="button" href="/settings">Settings…</a></p>"#,
        );
    }
    h.push_str(&weapons_table(&st));
    h.push_str("<h2>Players</h2>");
    if st.players.is_empty() {
        h.push_str("<p class=\"muted\">No one is playing.</p>");
        return h;
    }
    let team_mode = !st.team_scores.is_empty();
    let _ = write!(
        h,
        "<div class=\"scroll\"><table><thead><tr><th class=n>#</th><th>Player</th>{}<th class=n>Score</th><th class=n>K</th><th class=n>D</th>\
         <th class=n>Rating</th><th class=n>Ping</th><th>Address</th><th>State</th><th><span class=\"sr\">Actions</span></th></tr></thead><tbody>",
        if team_mode { "<th>Team</th>" } else { "" },
    );
    for p in &st.players {
        let name = if s.db.is_some() {
            format!(r#"<a href="/players/{}">{}</a>"#, url_part(&p.name), esc(&p.name))
        } else {
            esc(&p.name)
        };
        let name = format!("{}{name}", swatch(p.colour));
        let state = if p.alive { format!("{} hp", p.health) } else { r#"<span class="down">dead</span>"#.into() };
        let rating = p.rating.map_or("-".into(), |r| format!("{r:.0}"));
        let team = match p.team.filter(|_| team_mode) {
            Some(t) => format!("<td>{}{}</td>", swatch(TEAMS[t as usize].1), TEAMS[t as usize].0),
            None if team_mode => "<td>-</td>".into(),
            None => String::new(),
        };
        let addr = match p.bot_skill {
            Some(skill) => format!(r#"<span class="badge">bot</span> skill {skill}"#),
            None => esc(&p.addr),
        };
        let _ = write!(
            h,
            r##"<tr><td class=n>{}</td><td>{name}</td>{team}<td class=n>{}</td><td class=n>{}</td><td class=n>{}</td><td class=n>{rating}</td><td class=n>{} ms</td><td>{addr}</td><td>{state}</td><td class="actions"><button class="danger small" hx-post="/kick/{}" hx-target="#flash" hx-confirm="Kick {name_esc}?" aria-label="Kick {name_esc}">Kick</button></td></tr>"##,
            p.id,
            p.score,
            p.kills,
            p.deaths,
            p.ping_ms,
            p.id,
            name_esc = esc(&p.name),
        );
    }
    h.push_str("</tbody></table></div>");
    h
}

/// Every weapon with its stats, whether it's in play this round and whether
/// players spawn with it.
fn weapons_table(st: &Status) -> String {
    let mut h = String::from(
        "<h2>Weapons</h2><div class=\"scroll\"><table class=\"weapon-table\"><thead><tr><th>Weapon</th><th>This round</th>\
         <th>Spawn</th><th class=n>Damage</th><th class=n>Headshot</th><th class=n>Shots/s</th><th>Trigger</th>\
         <th>Shot</th><th class=n>Climb/shot</th></tr></thead><tbody>",
    );
    for w in Weapon::ALL {
        let ws = w.stats();
        let on = st.weapons.contains(&w);
        let (row, state) =
            if on { ("", r#"<span class="badge on">In play</span>"#) } else { (r#" class="off""#, r#"<span class="badge">Off</span>"#) };
        let spawn = match (st.spawn_weapon, st.secondary) {
            _ if w.thrown() && on => "one each",
            (SpawnWeapon::Fixed(f), _) if f == w => "primary",
            (_, SpawnWeapon::Fixed(f)) if f == w => "secondary",
            (SpawnWeapon::Random, _) if on => "random primary",
            (_, SpawnWeapon::Random) if on => "random secondary",
            _ => "-",
        };
        let climb = if ws.spray > 0.0 { format!("{:.2}°", ws.spray.to_degrees()) } else { "-".into() };
        let (rate, trigger, shot) = if w.thrown() {
            ("-".into(), "throw", "grenade")
        } else {
            let trigger = if ws.automatic { "auto" } else { "semi" };
            (format!("{:.1}", TICK_RATE as f32 / ws.fire_interval as f32), trigger, if ws.rocket { "rocket" } else { "hitscan" })
        };
        let _ = write!(
            h,
            r#"<tr{row}><th scope="row">{}</th><td>{state}</td><td>{spawn}</td><td class=n>{}</td><td class=n>{}</td><td class=n>{rate}</td><td>{trigger}</td><td>{shot}</td><td class=n>{climb}</td></tr>"#,
            ws.name,
            per_pellet(ws.damage, ws.pellets),
            per_pellet(ws.headshot_damage, ws.pellets),
        );
    }
    h.push_str("</tbody></table></div>");
    h
}

/// A weapon's damage for the weapons table: per pellet times the pellets
/// when it fires more than one.
fn per_pellet(damage: u16, pellets: u8) -> String {
    if pellets > 1 { format!("{damage} × {pellets}") } else { damage.to_string() }
}

async fn round(State(s): State<Shared>) -> Html<String> {
    let maps = map_files(s.maps.clone()).await;
    page("New round", &round_form(&s, &maps))
}

/// Picks a map from the maps folder, the weapons and the spawn weapon for a
/// new round, each set to what's in play now. It has its own page, since the
/// live view's refresh would undo the admin's choices.
fn round_form(s: &AppState, maps: &[String]) -> String {
    let st = s.status.borrow().clone();
    let mut h = String::from(
        "<h1>New round</h1><p class=\"lede\">Set up the next round. It starts as soon as you press the button, \
         and a round in progress ends without being scored. Everything starts out as it is now.</p>",
    );
    let dir = esc(&s.maps.display().to_string());
    if maps.is_empty() {
        let _ = write!(h, r#"<p class="muted">No maps in {dir}, so there's nothing to switch to.</p>"#);
        return h;
    }
    h.push_str(
        r##"<form class="round-form" hx-post="/new-round" hx-target="#round-flash" hx-confirm="Start a new round? A round in progress ends without being scored.">
<fieldset><legend>Map</legend>
<label for="map">Map file</label> <select id="map" name="map" required aria-describedby="map-hint">"##,
    );
    if !maps.contains(&st.map) {
        h.push_str(r#"<option value="">Pick a map</option>"#);
    }
    for m in maps {
        let selected = if *m == st.map { " selected" } else { "" };
        let _ = write!(h, r#"<option value="{0}"{selected}>{0}</option>"#, esc(m));
    }
    let _ = write!(
        h,
        r#"</select>
<p class="hint" id="map-hint">The .map files in {dir}. Now playing: {}.</p>
</fieldset>
<fieldset><legend>Mode</legend>
<p class="hint">The score and time limits stay as they are (see Settings). Ratings are kept per mode.</p>
<div class="choices">{}</div>
</fieldset>
<fieldset><legend>Weapons in play</legend>
<p class="hint">Spawners for weapons that are off stay empty.</p>
<div class="choices">"#,
        esc(&st.map),
        MODES
            .iter()
            .map(|(name, about)| {
                let checked = if *name == st.mode { " checked" } else { "" };
                format!(
                    r#"<label class="choice"><input type="radio" name="mode" value="{name}"{checked}><span class="choice-name">{name}</span><span class="choice-info">{about}</span></label>"#
                )
            })
            .collect::<String>(),
    );
    for w in Weapon::ALL {
        let ws = w.stats();
        let checked = if st.weapons.contains(&w) { " checked" } else { "" };
        let info = if w.thrown() {
            format!("{} damage · thrown · one each spawn, up to {}", ws.damage, ws.spare)
        } else {
            let trigger = if ws.automatic { "auto" } else { "semi" };
            format!("{} damage · {:.1} shots/s · {trigger}", ws.damage, TICK_RATE as f32 / ws.fire_interval as f32)
        };
        let _ = write!(
            h,
            r#"<label class="choice"><input type="checkbox" name="weapon" value="{0}"{checked}><span class="choice-name">{0}</span><span class="choice-info">{info}</span></label>"#,
            ws.name,
        );
    }
    h.push_str(
        "</div>\n</fieldset>\n<fieldset><legend>Spawn weapon</legend>\n\
         <p class=\"hint\">What everyone holds each time they spawn. Only weapons in play can be picked.</p>\n<div class=\"choices\">",
    );
    let radio = |h: &mut String, value: &str, label: &str, info: &str, checked: bool, weapon: bool| {
        let checked = if checked { " checked" } else { "" };
        let data = if weapon { " data-weapon" } else { "" };
        let _ = write!(
            h,
            r#"<label class="choice"><input type="radio" name="spawn" value="{value}"{data}{checked}><span class="choice-name">{label}</span><span class="choice-info">{info}</span></label>"#
        );
    };
    radio(&mut h, "random", "Random", "a different weapon in play each spawn", st.spawn_weapon == SpawnWeapon::Random, false);
    for w in Weapon::GUNS {
        radio(&mut h, w.name(), w.name(), "every spawn", st.spawn_weapon == SpawnWeapon::Fixed(w), true);
    }
    radio(&mut h, "none", "Nothing", "pick weapons up from spawners", st.spawn_weapon == SpawnWeapon::Nothing, false);
    let _ = write!(
        h,
        r#"</div>
</fieldset>
<p><button class="primary">Start new round</button></p>
</form>
<div id="round-flash" aria-live="polite"></div>
<script>{ROUND_JS}</script>
"#
    );
    h
}

/// Keeps the spawn weapon to one that's in play, the way `Game::new_round`
/// falls back: to the first weapon in, or to nothing.
const ROUND_JS: &str = "
(() => {
  const form = document.querySelector('.round-form');
  const sync = () => {
    const on = new Set([...form.querySelectorAll('input[name=weapon]:checked')].map(i => i.value));
    const radios = [...form.querySelectorAll('input[name=spawn]')];
    let lost = false;
    for (const r of radios.filter(r => 'weapon' in r.dataset)) {
      r.disabled = !on.has(r.value);
      lost ||= r.disabled && r.checked;
    }
    if (lost) {
      const next = radios.find(r => 'weapon' in r.dataset && !r.disabled) || radios.find(r => r.value === 'none');
      next.checked = true;
    }
  };
  form.addEventListener('change', sync);
  sync();
})();
";

fn skill_range((lo, hi): (u8, u8)) -> String {
    if lo == hi { lo.to_string() } else { format!("{lo}–{hi}") }
}

async fn settings(State(s): State<Shared>) -> Html<String> {
    page("Settings", &settings_form(&s))
}

/// The server's settings, each set to what it is now. Like the new-round
/// form, it has its own page so the live view's refresh can't undo edits.
fn settings_form(s: &AppState) -> String {
    let st = s.status.borrow().settings;
    let number = |id: &str, label: &str, value: u32, (min, max): (u32, u32), hint: &str| {
        format!(
            r#"<div class="field"><label for="{id}">{label}</label> <input id="{id}" name="{id}" type="number" min="{min}" max="{max}" value="{value}" required aria-describedby="{id}-hint">
<p class="hint" id="{id}-hint">{hint}</p></div>"#
        )
    };
    let skill = MAX_BOT_SKILL as u32;
    let fields = [
        r#"<fieldset><legend>Bots</legend>"#.to_string(),
        number(
            "lobby",
            "Lobby size",
            st.lobby as u32,
            (0, MAX_PLAYERS as u32),
            "While anyone is playing or watching, bots join until there are this many players, and one leaves for each person who joins. 0 for no bots.",
        ),
        number(
            "skill_min",
            "Lowest skill",
            st.bot_skill.0 as u32,
            (0, skill),
            &format!("Each bot plays at a skill picked from this range when it joins and every round: 0 stands still, 1 walks about, {skill} is about as good as a person."),
        ),
        number("skill_max", "Highest skill", st.bot_skill.1 as u32, (0, skill), "Bots in the game now pick a new skill as soon as the range changes."),
        "</fieldset>\n<fieldset><legend>Rounds</legend>".to_string(),
        number("score_limit", "Score limit", st.score_limit as u32, (0, i16::MAX as u32), "Kills to win a round (a team's, in team modes), 0 for none."),
        number("time_limit", "Round length (seconds)", st.time_limit_secs, TIME_LIMITS, "At the end the leader wins, or it's a draw."),
        number("intermission", "Intermission (seconds)", st.intermission_secs, INTERMISSIONS, "The pause between rounds."),
        "</fieldset>".to_string(),
    ];
    format!(
        r##"<h1>Settings</h1><p class="lede">Changes apply as soon as you save, to the round under way too. A round already past a new limit ends at once and is scored.</p>
<form class="settings-form" hx-post="/settings" hx-target="#settings-flash">
{}
<p><button class="primary">Save settings</button></p>
</form>
<div id="settings-flash" aria-live="polite"></div>
<p class="hint">The game and admin addresses, the database and the maps folder ({}) are set when the server starts; see <code>lansgibbing-server --help</code>.</p>
"##,
        fields.join("\n"),
        esc(&s.maps.display().to_string()),
    )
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
/// mode, the checked weapons and the spawn weapon. Leaving the mode or spawn
/// weapon out keeps the current one.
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
    let mode = match form.iter().find(|(k, _)| k == "mode") {
        None => None,
        Some((_, v)) => match MODES.iter().find(|(m, _)| m == v) {
            Some(&(m, _)) => Some(m),
            None => return flash("error", "Pick a mode."),
        },
    };
    if weapons.is_empty() {
        return flash("error", "Pick at least one weapon.");
    }
    let spawn = match form.iter().find(|(k, _)| k == "spawn").map(|(_, v)| v.as_str()) {
        None => None,
        Some("random") => Some(SpawnWeapon::Random),
        Some("none") => Some(SpawnWeapon::Nothing),
        Some(name) => match Weapon::from_name(name) {
            Some(w) if w.thrown() => return flash("error", "Grenades are thrown, not held; pick a spawn weapon."),
            Some(w) if weapons.contains(&w) => Some(SpawnWeapon::Fixed(w)),
            Some(w) => return flash("error", &format!("Players can't spawn with the {}, since it's off.", w.name())),
            None => return flash("error", "Pick a spawn weapon."),
        },
    };
    let path = s.maps.join(format!("{name}.map"));
    match tokio::task::spawn_blocking(move || Map::load(&path).map_err(|e| e.to_string())).await {
        Ok(Ok(map)) => command(&s, &headers, Action::NewRound { map: Arc::new(map), mode, weapons, spawn }).await,
        Ok(Err(e)) => flash("error", &format!("Can't load {name}.map: {e}")),
        Err(e) => flash("error", &e.to_string()),
    }
}

async fn save_settings(State(s): State<Shared>, headers: HeaderMap, Form(form): Form<HashMap<String, String>>) -> Response {
    if !headers.contains_key("hx-request") {
        return forbidden();
    }
    let field = |name: &str, label: &str, (min, max): (u32, u32)| {
        form.get(name)
            .and_then(|v| v.trim().parse::<u32>().ok())
            .filter(|n| (min..=max).contains(n))
            .ok_or_else(|| format!("{label} is a number from {min} to {max}."))
    };
    let skill = MAX_BOT_SKILL as u32;
    let parsed = (|| {
        let lobby = field("lobby", "The lobby size", (0, MAX_PLAYERS as u32))?;
        let lo = field("skill_min", "The lowest skill", (0, skill))?;
        let hi = field("skill_max", "The highest skill", (0, skill))?;
        if lo > hi {
            return Err("The lowest skill can't be over the highest.".to_string());
        }
        Ok(Settings {
            lobby: lobby as usize,
            bot_skill: (lo as u8, hi as u8),
            score_limit: field("score_limit", "The score limit", (0, i16::MAX as u32))? as i16,
            time_limit_secs: field("time_limit", "The round length", TIME_LIMITS)?,
            intermission_secs: field("intermission", "The intermission", INTERMISSIONS)?,
        })
    })();
    match parsed {
        Ok(settings) => command(&s, &headers, Action::Settings(settings)).await,
        Err(e) => flash("error", &e),
    }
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
            "SELECT r.mode, p.name, r.rating, r.rounds, r.wins, r.kills, r.deaths, r.shots, r.hits, r.headshots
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
                (r.get::<_, i64>(7)?, r.get::<_, i64>(8)?, r.get::<_, i64>(9)?),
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
    for (m, name, rating, rounds, wins, kills, deaths, (shots, hits, headshots)) in &rows {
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
                 <th class=n>K/D</th><th class=n>Accuracy</th><th class=n>Headshots</th></tr></thead><tbody>",
                esc(m)
            );
        }
        rank += 1;
        let _ = write!(
            h,
            r#"<tr><td class=n>{rank}</td><td><a href="/players/{}">{}</a></td><td class=n>{rating:.0}</td><td class=n>{rounds}</td><td class=n>{wins}</td><td class=n>{kills}</td><td class=n>{deaths}</td><td class=n>{}</td><td class=n>{}</td><td class=n>{}</td></tr>"#,
            url_part(name),
            esc(name),
            kd(*kills, *deaths),
            pct(*hits, *shots),
            pct(*headshots, *hits),
        );
    }
    if mode.is_some() {
        h.push_str("</tbody></table>");
    }
    page("Leaderboard", &h).into_response()
}

/// SQL that's true when the `match_players` row `mp` won its match `m`:
/// the player did, or their team.
pub(crate) const WON: &str = "(m.winner_id IS mp.player_id OR (mp.team IS NOT NULL AND mp.team IS m.winning_team))";

struct MatchRow {
    id: i64,
    map: String,
    mode: String,
    started_at: i64,
    ended_at: i64,
    winner: Option<String>,
    winning_team: Option<u8>,
    players: i64,
}

impl MatchRow {
    fn winner_html(&self) -> String {
        match self.winning_team.and_then(|t| TEAMS.get(t as usize)) {
            Some(&(name, colour)) => format!("{}{name} team", swatch(colour)),
            None => winner_html(&self.winner),
        }
    }
}

const MATCH_COLUMNS: &str = "m.id, m.map, m.mode, m.started_at, m.ended_at, w.name,
    (SELECT count(*) FROM match_players mp WHERE mp.match_id = m.id), m.winning_team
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
        winning_team: r.get(7)?,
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
                m.winner_html(),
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
            "SELECT p.name, mp.score, mp.kills, mp.deaths, mp.rating_before, mp.rating_after, mp.shots, mp.hits,
                    mp.headshots, mp.team
             FROM match_players mp JOIN players p ON p.id = mp.player_id
             WHERE mp.match_id = ? ORDER BY mp.team, mp.score DESC, mp.kills DESC, p.name",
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
                    (r.get::<_, i64>(6)?, r.get::<_, i64>(7)?, r.get::<_, i64>(8)?),
                    r.get::<_, Option<u8>>(9)?,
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
        m.winner_html(),
    );
    let team_mode = players.iter().any(|p| p.7.is_some());
    let _ = write!(
        h,
        "<table><thead><tr><th>Player</th>{}<th class=n>Score</th><th class=n>Kills</th><th class=n>Deaths</th>\
         <th class=n>Accuracy</th><th class=n>Headshots</th><th class=n>Rating</th><th class=n>Change</th></tr></thead><tbody>",
        if team_mode { "<th>Team</th>" } else { "" },
    );
    for (name, score, kills, deaths, before, after, (shots, hits, headshots), team) in &players {
        let team = match team.and_then(|t| TEAMS.get(t as usize)) {
            Some(&(team, colour)) => format!("<td>{}{team}</td>", swatch(colour)),
            None if team_mode => "<td>-</td>".into(),
            None => String::new(),
        };
        let _ = write!(
            h,
            r#"<tr><td><a href="/players/{}">{}</a></td>{team}<td class=n>{score}</td><td class=n>{kills}</td><td class=n>{deaths}</td><td class=n>{}</td><td class=n>{headshots}</td><td class=n>{after:.0}</td><td class=n>{}</td></tr>"#,
            url_part(name),
            esc(name),
            pct(*hits, *shots),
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
        let mut stmt = c.prepare(&format!(
            "SELECT m.id, m.ended_at, m.map, m.mode, mp.score, mp.kills, mp.deaths, mp.rating_before,
                    mp.rating_after, {WON}, mp.shots, mp.hits
             FROM match_players mp JOIN matches m ON m.id = mp.match_id
             WHERE mp.player_id = ?1 ORDER BY m.id DESC LIMIT ?2"
        ))?;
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
                    (r.get::<_, i64>(10)?, r.get::<_, i64>(11)?),
                ))
            })?
            .collect::<rusqlite::Result<Vec<_>>>()?;
        let stats = stats::player_stats(c, id)?;
        Ok(Some((name, created, seen, colour, ratings, recent, stats)))
    })
    .await;
    let (name, created, seen, colour, ratings, recent, stats) = match found {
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
    let (tiles, sections) = stats.as_ref().map(stats::player_html).unwrap_or_default();
    h.push_str(&tiles);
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
    h.push_str(&sections);
    if !recent.is_empty() {
        h.push_str(
            "<h2>Recent rounds</h2><table><thead><tr><th class=n>#</th><th>Ended</th><th>Map</th><th>Mode</th>\
             <th class=n>Score</th><th class=n>K</th><th class=n>D</th><th class=n>Accuracy</th><th class=n>Change</th>\
             <th></th></tr></thead><tbody>",
        );
        for (id, ended, map, mode, score, kills, deaths, before, after, won, (shots, hits)) in &recent {
            let _ = write!(
                h,
                r#"<tr><td class=n><a href="/matches/{id}">{id}</a></td><td>{}</td><td>{}</td><td>{}</td><td class=n>{score}</td><td class=n>{kills}</td><td class=n>{deaths}</td><td class=n>{}</td><td class=n>{}</td><td>{}</td></tr>"#,
                time_html(*ended),
                esc(map),
                esc(mode),
                pct(*hits, *shots),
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

/// Where the nav links go, by the title of the page they open.
const NAV: [(&str, &str); 6] = [
    ("/", "Live"),
    ("/round", "New round"),
    ("/settings", "Settings"),
    ("/leaderboard", "Leaderboard"),
    ("/matches", "Rounds"),
    ("/stats", "Stats"),
];

fn page(title: &str, body: &str) -> Html<String> {
    let mut nav = String::new();
    for (href, label) in NAV {
        let current = if label == title { r#" aria-current="page""# } else { "" };
        let _ = write!(nav, r#"<a href="{href}"{current}>{label}</a>"#);
    }
    Html(format!(
        r##"<!doctype html>
<html lang="en">
<head>
<meta charset="utf-8">
<meta name="viewport" content="width=device-width, initial-scale=1">
<title>{title} · LANsgibbing admin</title>
<style>{CSS}</style>
<script src="/htmx.min.js"></script>
</head>
<body>
<a class="skip" href="#main">Skip to content</a>
<header><span class="brand">LANsgibbing<span class="brand-sub">admin</span></span>
<nav aria-label="Admin pages">{nav}</nav>
<span class="version">{version}</span></header>
<main id="main" tabindex="-1">
{body}
</main>
<script>{LOCAL_TIME_JS}</script>
</body>
</html>"##,
        title = esc(title),
        version = esc(crate::VERSION),
    ))
}

/// Neon on near-black, with a light version for people who ask for it. Every
/// text colour keeps at least 4.5:1 contrast on the backgrounds it sits on,
/// state is always spelled out in words as well as colour, and nothing moves
/// for people who prefer reduced motion.
const CSS: &str = "
:root { color-scheme: dark;
        --bg: #07070d; --panel: #10101c; --raised: #191930; --fg: #e8e8f2; --muted: #a3a3c2; --line: #2e2e4d;
        --cyan: #00e5ff; --pink: #ff4fa3; --ok: #3dffa2; --danger: #ff5c7a; --focus: #f5e000;
        --primary: #f5e000; --on-primary: #07070d; --grid: rgb(0 229 255 / .045);
        --glow: 0 0 .5em rgb(0 229 255 / .45); --title-shadow: 2px 0 var(--pink);
        --mono: ui-monospace, 'JetBrains Mono', 'Cascadia Mono', 'Fira Code', Menlo, Consolas, monospace; }
@media (prefers-color-scheme: light) {
  :root { color-scheme: light;
          --bg: #f2f2f8; --panel: #ffffff; --raised: #e6e6f2; --fg: #12121f; --muted: #4f4f6e; --line: #c2c2d8;
          --cyan: #00677a; --pink: #b0005c; --ok: #00703f; --danger: #b3002d; --focus: #b0005c;
          --primary: #12121f; --on-primary: #ffffff; --grid: rgb(0 103 122 / .06);
          --glow: none; --title-shadow: none; }
}
* { box-sizing: border-box; }
html { background: var(--bg); }
body { margin: 0; min-height: 100vh; color: var(--fg); font: 16px/1.5 system-ui, sans-serif;
       background: linear-gradient(var(--grid) 1px, transparent 1px) 0 0 / 100% 32px,
                   linear-gradient(90deg, var(--grid) 1px, transparent 1px) 0 0 / 32px 100%, var(--bg); }
:focus-visible { outline: 3px solid var(--focus); outline-offset: 2px; }
.skip { position: absolute; left: 16px; top: -3em; padding: .5em 1em; background: var(--primary); color: var(--on-primary); z-index: 1; }
.skip:focus { top: .5em; }
.sr { position: absolute; width: 1px; height: 1px; overflow: hidden; clip-path: inset(50%); white-space: nowrap; }

header { display: flex; flex-wrap: wrap; align-items: center; gap: .4em 1.6em; padding: .7em 16px;
         background: var(--panel); border-bottom: 2px solid var(--cyan); box-shadow: var(--glow); }
.brand { font: 700 1.1em var(--mono); letter-spacing: .12em; text-transform: uppercase; color: var(--cyan);
         text-shadow: var(--title-shadow); }
.brand-sub { margin-left: .6em; color: var(--pink); font-weight: 400; text-shadow: none; }
.brand-sub::before { content: '// '; }
nav { display: flex; flex-wrap: wrap; gap: .2em; }
nav a { font: .9em var(--mono); text-transform: uppercase; letter-spacing: .08em; color: var(--fg);
        padding: .45em .8em; border-bottom: 2px solid transparent; }
nav a:hover { color: var(--cyan); text-decoration: none; border-bottom-color: var(--cyan); }
nav a[aria-current=page] { color: var(--cyan); border-bottom-color: var(--pink); }
.version { margin-left: auto; font: .8em var(--mono); color: var(--muted); }

main { max-width: 72rem; margin: 0 auto; padding: 1.2em 16px 4em; overflow-x: auto; }
main:focus { outline: none; }
a { color: var(--cyan); text-decoration: none; }
a:hover { text-decoration: underline; }
h1, h2, legend { font-family: var(--mono); text-transform: uppercase; letter-spacing: .1em; }
h1 { font-size: 1.6em; margin: .3em 0 .6em; color: var(--cyan); text-shadow: var(--title-shadow); }
h2 { font-size: 1.05em; margin: 2em 0 .6em; color: var(--pink); }
h2::before { content: '> '; color: var(--muted); }
.lede { max-width: 42em; }
.muted, .summary, .hint { color: var(--muted); }
.hint { font-size: .9em; margin: .3em 0 .8em; }
.up { color: var(--ok); }
.down { color: var(--danger); }

.stats { display: grid; grid-template-columns: repeat(auto-fill, minmax(11rem, 1fr)); gap: .6em; margin: 0 0 1em; }
.stats div { background: var(--panel); border: 1px solid var(--line); border-top: 2px solid var(--cyan);
             padding: .6em .8em; clip-path: polygon(0 0, 100% 0, 100% calc(100% - 10px), calc(100% - 10px) 100%, 0 100%); }
.stats dt { font: .75em var(--mono); text-transform: uppercase; letter-spacing: .1em; color: var(--muted); }
.stats dd { margin: .2em 0 0; font-size: 1.15em; font-weight: 600; font-variant-numeric: tabular-nums; overflow-wrap: anywhere; }
.badge { display: inline-block; font: 600 .72rem/1 var(--mono); text-transform: uppercase; letter-spacing: .08em;
         padding: .3em .5em; border: 1px solid currentColor; color: var(--muted); vertical-align: .15em; }
.badge.on { color: var(--ok); }

.scroll { position: relative; overflow-x: auto; }
table { border-collapse: collapse; width: 100%; font-variant-numeric: tabular-nums; background: var(--panel);
        border: 1px solid var(--line); }
th, td { text-align: left; padding: .5em .7em; border-bottom: 1px solid var(--line); white-space: nowrap; }
thead th { font: .75em var(--mono); text-transform: uppercase; letter-spacing: .08em; color: var(--muted);
           background: var(--raised); border-bottom: 1px solid var(--cyan); }
tbody th { font-weight: 600; text-transform: capitalize; }
tbody th[scope=row] { text-transform: none; }
tbody tr:hover { background: var(--raised); }
tr.off th, tr.off td { color: var(--muted); }
.n { text-align: right; }
.actions { text-align: right; }
.swatch { display: inline-block; width: .8em; height: .8em; margin-right: .5em; border: 1px solid var(--line);
          vertical-align: -.05em; }
.pager { margin-top: 1em; }
.pager a { margin-right: 1em; }

button, .button { display: inline-block; font: 600 .85em var(--mono); text-transform: uppercase; letter-spacing: .08em;
                  padding: .6em 1.1em; min-height: 2.6em; border: 1px solid var(--cyan); background: transparent;
                  color: var(--cyan); cursor: pointer; text-decoration: none; }
button:hover, .button:hover { background: var(--cyan); color: var(--bg); text-decoration: none; }
button.small { padding: .35em .8em; min-height: 2.2em; }
button.danger { border-color: var(--danger); color: var(--danger); }
button.danger:hover { background: var(--danger); color: var(--bg); }
button.primary { font-size: 1em; padding: .8em 1.6em; border-color: var(--primary); background: var(--primary);
                 color: var(--on-primary); clip-path: polygon(0 0, 100% 0, 100% calc(100% - 12px), calc(100% - 12px) 100%, 0 100%); }
button.primary:hover { filter: brightness(1.1); }
.toolbar { display: flex; flex-wrap: wrap; gap: .6em; margin: 1em 0; }

.flash { padding: .6em .9em; border: 1px solid currentColor; border-left-width: 4px; background: var(--panel); }
.flash.ok { color: var(--ok); }
.flash.ok::before { content: 'OK  '; font: 600 .85em var(--mono); }
.flash.error { color: var(--danger); }
.flash.error::before { content: 'Error  '; font: 600 .85em var(--mono); }

.round-form { max-width: 48rem; }
fieldset { margin: 0 0 1.2em; padding: .8em 1em 1em; background: var(--panel); border: 1px solid var(--line);
           border-top: 2px solid var(--pink); }
legend { padding: 0 .4em; font-size: .9em; color: var(--pink); }
label[for] { display: block; font-weight: 600; margin-bottom: .3em; }
select { font: inherit; min-height: 2.6em; min-width: 14rem; padding: .4em .6em; border: 1px solid var(--line);
         background: var(--bg); color: var(--fg); }
select:hover { border-color: var(--cyan); }
.settings-form { max-width: 48rem; }
.field + .field { margin-top: .8em; }
input[type=number] { font: inherit; width: 7em; min-height: 2.6em; padding: .4em .6em; border: 1px solid var(--line);
                     background: var(--bg); color: var(--fg); }
input[type=number]:hover { border-color: var(--cyan); }
.choices { display: grid; grid-template-columns: repeat(auto-fill, minmax(13rem, 1fr)); gap: .5em; }
.choice { display: grid; grid-template-columns: auto 1fr; column-gap: .6em; align-items: center; padding: .6em .8em;
          border: 1px solid var(--line); background: var(--bg); cursor: pointer; }
.choice:hover { border-color: var(--cyan); }
.choice:has(input:checked) { border-color: var(--cyan); background: var(--raised); box-shadow: inset 3px 0 var(--cyan); }
.choice:has(input:disabled) { cursor: not-allowed; opacity: .55; }
.choice:has(input:focus-visible) { outline: 3px solid var(--focus); outline-offset: 2px; }
.choice input { width: 1.15em; height: 1.15em; margin: 0; accent-color: var(--cyan); grid-row: span 2; }
.choice input:focus-visible { outline: none; }
.choice-name { font-weight: 600; text-transform: capitalize; }
.choice-info { grid-column: 2; font-size: .85em; color: var(--muted); }

.chart { display: block; width: 100%; min-width: 30rem; height: auto; background: var(--panel);
         border: 1px solid var(--line); }
.chart text { fill: var(--muted); font: 12px var(--mono); }
.chart text.value { fill: var(--fg); font-weight: 600; }
.chart .grid { stroke: var(--line); stroke-width: 1; }
.chart .bar { fill: var(--cyan); pointer-events: none; }
.chart .line { fill: none; stroke: var(--cyan); stroke-width: 2; stroke-linejoin: round; stroke-linecap: round;
               pointer-events: none; }
.chart .dot { fill: var(--cyan); stroke: var(--panel); stroke-width: 2; pointer-events: none; }
.chart .hit { fill: transparent; }
.chart .hit:hover { fill: var(--raised); }
.scroll + .scroll { margin-top: 1em; }

.pulse { display: inline-block; width: .5em; height: .5em; margin-right: .5em; vertical-align: .15em;
         background: var(--ok); border-radius: 50%; }
@media (prefers-reduced-motion: no-preference) {
  .pulse { animation: pulse 1.6s ease-in-out infinite; }
  @keyframes pulse { 50% { opacity: .3; } }
}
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

/// `n` as a whole percentage of `of`, or a muted dash when `of` is 0.
fn pct(n: i64, of: i64) -> String {
    if of == 0 {
        return "<span class=\"muted\">-</span>".into();
    }
    format!("{:.0}%", n as f64 * 100.0 / of as f64)
}

/// "3h 05m", "12m 30s" or "45s": totals too long for `clock` to read well.
fn duration(secs: i64) -> String {
    let secs = secs.max(0);
    let (h, m, s) = (secs / 3600, secs / 60 % 60, secs % 60);
    if h > 0 {
        format!("{h}h {m:02}m")
    } else if m > 0 {
        format!("{m}m {s:02}s")
    } else {
        format!("{s}s")
    }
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
    fn decodes_base64() {
        assert_eq!(base64_decode("YWRtaW46aHVudGVyMg==").as_deref(), Some(&b"admin:hunter2"[..]));
        assert_eq!(base64_decode("OnA").as_deref(), Some(&b":p"[..]));
        assert_eq!(base64_decode(""), Some(vec![]));
        assert_eq!(base64_decode("a b"), None);
    }

    #[test]
    fn generates_passwords() {
        let (a, b) = (generate_password(), generate_password());
        assert_eq!(a.len(), 14);
        assert_ne!(a, b);
        assert!(same(a.as_bytes(), a.as_bytes()) && !same(a.as_bytes(), b.as_bytes()));
    }

    #[test]
    fn formats_times() {
        assert_eq!(utc(0), "1970-01-01 00:00");
        assert_eq!(utc(951_825_600), "2000-02-29 12:00");
        assert_eq!(utc(1_796_000_000), "2026-11-30 00:53");
        assert_eq!(clock(65), "1:05");
        assert_eq!(clock(3_725), "1:02:05");
        assert_eq!(clock(-3), "0:00");
        assert_eq!(duration(45), "45s");
        assert_eq!(duration(750), "12m 30s");
        assert_eq!(duration(11_100), "3h 05m");
        assert_eq!(pct(1, 3), "33%");
        assert!(pct(0, 0).contains("muted"));
    }
}
