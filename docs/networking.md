# Networking

The server runs the game at 64 ticks a second and is the only authority on
what happened. Clients send one input per tick, predict their own movement
from it, and draw everyone else from snapshots. The full wire format is in
[PROTOCOL.md](../protocol/PROTOCOL.md).

## Lag compensation

Clients draw other players about 31 ms in the past. Each input carries the
tick the client was drawing, and the server traces that input's shot against
players rewound to it (up to 330 ms), so a shot hits if it was on target on
the shooter's screen. The e2e tests shoot 0.2 m behind a strafing target's
centre: every shot hits with lag compensation, and about 1 in 10 without it.

Rockets aren't lag compensated.

## Prediction

The client runs the same movement and collision code as the server, in the
same f32 maths, and replays its unacknowledged inputs on each snapshot. The
prediction error is exactly 0, and the e2e bots fail if it ever passes 1 mm.
Vehicles are the exception: only the server simulates them, and clients
interpolate them from snapshots.

## Rate limiting

Each connection may send a burst of 128 packets, refilled at 128 a second
(twice the input rate). Extra packets are dropped, and a client that keeps
sending at 4x the input rate or more is disconnected.

## No delta snapshots

A full 16-player snapshot is about 500 bytes. That's about 4 Mbit/s for the
whole server at 64 Hz, nothing on a LAN, so snapshots stay full and simple.
