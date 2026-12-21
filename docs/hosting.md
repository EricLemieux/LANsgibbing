# Hosting

## Running a server

From a release, run `lansgibbing-server`. From source, `just server` does the
same through cargo and passes any arguments on.

```
just server                                  # 0.0.0.0:7777, every map and mode in turn, admin at http://127.0.0.1:7780/
just server --map vale --mode team-deathmatch  # one map, one mode
just server --map dust2,vale,medina          # those maps, every mode
just server --mode team-deathmatch,capture-the-flag  # every map, those modes
just server --lobby 4 --bot-skill 6-10       # up to 4 players, bots of skill 6 to 10
just server --weapons rifle,sniper           # spawn with a random one of those, plus a pistol
just server --weapons sniper --spawn-weapon sniper
just server --no-db --lobby 0                # throwaway run: nothing saved, no bots
```

Players connect to the machine's LAN address on UDP port 7777. Open that port
in the host's firewall if they can't.

## Options

`just server --help` (or `lansgibbing-server --help`) prints these:

| Option | Default | What it does |
|---|---|---|
| `--bind ADDR` | `0.0.0.0:7777` | UDP address to listen on |
| `--map LIST` | every map in `--maps` | Maps to play, comma-separated: names in `--maps` or paths to `.map` files |
| `--maps DIR` | `maps` | Folder of `.map` files to play and that the web admin can switch to |
| `--mode LIST` | all of them | Modes to play, comma-separated: `free-for-all`, `team-deathmatch`, `capture-the-flag`, `conquest`, `turkey-hunt` |
| `--score-limit N` | the mode's | Score to win a round (a team's in team modes), in every mode; 0 for none |
| `--time-limit SECS` | 600 | Round length |
| `--intermission SECS` | 10 | Pause between rounds |
| `--weapons LIST` | `pistol,rifle,sniper,rocket,grenade,shotgun` | Weapons in the game |
| `--spawn-weapon NAME` | the mode's | One of `--weapons` other than `grenade`, `none`, or `random` |
| `--db PATH` | `data/lansgibbing.db` | SQLite file for players, ratings and results |
| `--no-db` | | Save nothing, rate nobody |
| `--admin ADDR` | `127.0.0.1:7780` | Web admin address |
| `--no-admin` | | No web admin |
| `--lobby N` | 8 | Fill with bots up to N players; 0 for no bots |
| `--bot-skill MIN-MAX` | `3-8` | Range each bot's skill is picked from |
| `-V`, `--version` | | Print the version |

The [web admin](web-admin.md) can change the lobby size, bot skill, score
limit, time limit and intermission while the server runs, and start a round
on another map in another mode with other weapons.

## Game modes

**Free-for-all.** Everyone against everyone. Players spawn with a random weapon
from `--weapons` and a pistol. First to 20 kills wins the round.

**Team deathmatch.** Red against blue. Players spawn with a rifle and a pistol,
and teammates can't hurt each other. Joiners go on the smaller team, and at
the start of every round the server shuffles everyone into teams of even
strength by rating. First team to 100 kills wins. Maps can give each team its
own spawns.

**Capture the flag.** Teams as in team deathmatch, and each has a flag at its
base. Walk onto the other team's flag to pick it up, and bring it to your own
base while your flag is home to capture it. A carrier who dies, leaves or gets
into a vehicle drops the flag. Walk onto your own dropped flag to send it
home; left alone, it goes home after 30 s. First team to 3 captures wins.
Kills score for the killer but not the team. Needs a map with a flag for each
team; the server won't start the mode on a map without them.

**Conquest.** Teams as in team deathmatch, fighting over the map's points,
named A, B, C and so on. Stand inside a point's circle (5 m round) with nobody
from the other team in it to take it: 10 s alone, 5 s with two, a bit over 3 s
with three or more. With both teams inside, it doesn't move. A taken point
scores 1 for its team every 10 s it's held. First team to 100 wins. Needs a
map with points.

**Turkey hunt.** Everyone against everyone, spawning as in free-for-all. The
first player to make a kill is the turkey, and whoever kills the turkey takes
over. A turkey who dies any other way leaves nobody the turkey until the next
kill. Every second as the turkey scores 1, and the first to 90 wins. Everyone
sees a marker over the turkey, through walls.

Every shipped map has flags and points. In other modes they aren't drawn and
do nothing.

## Weapons

`--weapons` sets which weapons are in play. Random weapon spawners pick from
that list, and spawners for any other weapon stay empty. `--spawn-weapon`
sets what players spawn holding in place of the mode's choice. Every mode also
gives a pistol as the second weapon. With `grenade` in `--weapons`, everyone
also spawns with one grenade and gets more from grenade spawners; leave it out
for a game without them. The grenade can't be the spawn weapon, since it's
thrown rather than held.

## Bots

While at least one person is playing or watching, the server adds bots until
there are `--lobby` players, and drops one each time a person joins. A person
who joins a full game takes a bot's place. When the last person leaves, the
bots leave too. Bots running elsewhere with `lansgibbing-bot` count toward the
lobby like people. See [Bots](bots.md).

## Rounds

A round ends at the score limit or the time limit, whichever comes first.
The scoreboard shows during the intermission, then the next round starts on
the next map in the next mode. Finished rounds go into the database and move
ratings; see [Players and ratings](ratings.md).

The server plays every map in every mode it can, once each, then starts over.
Each pass goes through the maps in order, with each map's mode one further on
than last pass, so both change from round to round. With the 6 maps and 5
modes in `maps/`, that's 30 rounds. Modes a map lacks the objectives for
(capture-the-flag with no flags, conquest with no points) are skipped, and the
server says so at startup. With one map and one mode, every round is on that
map in that mode.

Each mode brings its own score limit and spawn weapon unless `--score-limit`
or `--spawn-weapon` is set, which holds for every mode. The weapons in play
stay the same. A round the admin starts from the web admin doesn't move the
rotation: the next intermission still ends on the map the live page lists as
Next.
