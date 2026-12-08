# Hosting

## Running a server

From a release, run `lansgibbing-server`. From source, `just server` does the
same through cargo and passes any arguments on.

```
just server                                  # 0.0.0.0:7777, maps/shipment.map, admin at http://127.0.0.1:7780/
just server --map maps/vale.map --mode team-deathmatch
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
| `--map PATH` | `maps/shipment.map` | Map to start on |
| `--maps DIR` | `maps` | Folder of `.map` files the web admin can switch to |
| `--mode NAME` | `free-for-all` | `free-for-all` or `team-deathmatch` |
| `--score-limit N` | 20 FFA, 100 TDM | Kills to win a round (a team's in team modes); 0 for none |
| `--time-limit SECS` | 600 | Round length |
| `--intermission SECS` | 10 | Pause between rounds |
| `--weapons LIST` | `pistol,rifle,sniper,rocket` | Weapons in the game |
| `--spawn-weapon NAME` | the mode's | One of `--weapons`, `none`, or `random` |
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

## Weapons

`--weapons` sets which weapons are in play. Random weapon spawners pick from
that list, and spawners for any other weapon stay empty. `--spawn-weapon`
sets what players spawn holding in place of the mode's choice. Every mode also
gives a pistol as the second weapon.

## Bots

While at least one person is playing or watching, the server adds bots until
there are `--lobby` players, and drops one each time a person joins. A person
who joins a full game takes a bot's place. When the last person leaves, the
bots leave too. Bots running elsewhere with `lansgibbing-bot` count toward the
lobby like people. See [Bots](bots.md).

## Rounds

A round ends at the score limit or the time limit, whichever comes first.
The scoreboard shows during the intermission, then the next round starts on
the same map. Finished rounds go into the database and move ratings; see
[Players and ratings](ratings.md).
