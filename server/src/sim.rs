//! Authoritative simulation. Knows nothing about the network.

use std::collections::VecDeque;

use crate::protocol::{EntityState, Input, ARENA_HALF_SIZE, MAX_PITCH, MAX_PLAYERS, MOVE_SPEED, TICK_RATE};

const MAX_QUEUED_INPUTS: usize = 4;

pub struct Player {
    pub name: String,
    pub pos: [f32; 3],
    pub yaw: f32,
    pub pitch: f32,
    queue: VecDeque<Input>,
    last_queued_seq: u32,
    /// Repeated on ticks where the queue is empty.
    current: Input,
    /// Newest input seq that has been simulated; 0 before the first.
    pub last_input_seq: u32,
}

impl Player {
    fn new(name: String, pos: [f32; 3]) -> Self {
        Self {
            name,
            pos,
            yaw: 0.0,
            pitch: 0.0,
            queue: VecDeque::new(),
            last_queued_seq: 0,
            current: Input::default(),
            last_input_seq: 0,
        }
    }
}

#[derive(Default)]
pub struct World {
    pub tick: u32,
    players: [Option<Player>; MAX_PLAYERS],
}

impl World {
    pub fn player(&self, id: u8) -> Option<&Player> {
        self.players.get(id as usize)?.as_ref()
    }

    pub fn players(&self) -> impl Iterator<Item = (u8, &Player)> {
        self.players.iter().enumerate().filter_map(|(i, p)| Some((i as u8, p.as_ref()?)))
    }

    pub fn add_player(&mut self, id: u8, name: String) {
        let pos = spawn_point(id);
        self.players[id as usize] = Some(Player::new(name, pos));
    }

    pub fn remove_player(&mut self, id: u8) -> Option<Player> {
        self.players.get_mut(id as usize)?.take()
    }

    /// Queues an input. Stale or duplicate seqs are dropped, and the queue
    /// keeps only the newest MAX_QUEUED_INPUTS.
    pub fn push_input(&mut self, id: u8, input: Input) {
        let Some(Some(p)) = self.players.get_mut(id as usize) else { return };
        if input.seq <= p.last_queued_seq {
            return;
        }
        p.last_queued_seq = input.seq;
        p.queue.push_back(input);
        while p.queue.len() > MAX_QUEUED_INPUTS {
            p.queue.pop_front();
        }
    }

    pub fn step(&mut self) {
        self.tick = self.tick.wrapping_add(1);
        for p in self.players.iter_mut().flatten() {
            if let Some(next) = p.queue.pop_front() {
                p.current = next;
                p.last_input_seq = next.seq;
            }
            let input = p.current;
            apply_input(p, &input);
        }
    }

    pub fn snapshot(&self) -> Vec<EntityState> {
        self.players()
            .map(|(id, p)| EntityState { player_id: id, pos: p.pos, yaw: p.yaw, pitch: p.pitch })
            .collect()
    }
}

/// Movement rule from PROTOCOL.md. The client mirrors this for prediction.
fn apply_input(p: &mut Player, input: &Input) {
    p.yaw = input.yaw.rem_euclid(std::f32::consts::TAU);
    p.pitch = input.pitch.clamp(-MAX_PITCH, MAX_PITCH);

    let (mut mx, mut my) = (input.move_x, input.move_y);
    let len = (mx * mx + my * my).sqrt();
    if len > 1.0 {
        mx /= len;
        my /= len;
    }
    let (sin, cos) = p.yaw.sin_cos();
    let step = MOVE_SPEED / TICK_RATE as f32;
    // right = (cos, 0, -sin), forward = (-sin, 0, -cos)
    let dx = (cos * mx - sin * my) * step;
    let dz = (-sin * mx - cos * my) * step;
    p.pos[0] = (p.pos[0] + dx).clamp(-ARENA_HALF_SIZE, ARENA_HALF_SIZE);
    p.pos[2] = (p.pos[2] + dz).clamp(-ARENA_HALF_SIZE, ARENA_HALF_SIZE);
}

/// Players start on a 5 m radius circle so they don't overlap.
fn spawn_point(id: u8) -> [f32; 3] {
    let angle = id as f32 / MAX_PLAYERS as f32 * std::f32::consts::TAU;
    [5.0 * angle.cos(), 0.0, 5.0 * angle.sin()]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn input(seq: u32, move_x: f32, move_y: f32, yaw: f32) -> Input {
        Input { seq, move_x, move_y, yaw, ..Default::default() }
    }

    fn pos(w: &World) -> [f32; 3] {
        w.player(0).unwrap().pos
    }

    #[test]
    fn forward_at_zero_yaw_is_minus_z() {
        let mut w = World::default();
        w.add_player(0, "a".into());
        let start = pos(&w);
        for seq in 1..=30 {
            w.push_input(0, input(seq, 0.0, 1.0, 0.0));
            w.step();
        }
        let end = pos(&w);
        assert!((end[0] - start[0]).abs() < 1e-4);
        assert!((end[2] - start[2] + MOVE_SPEED).abs() < 1e-3, "moved {} m", start[2] - end[2]);
        assert_eq!(w.player(0).unwrap().last_input_seq, 30);
    }

    #[test]
    fn right_at_quarter_turn_is_minus_z() {
        // Turning left 90 degrees makes "right" point at -Z.
        let mut w = World::default();
        w.add_player(0, "a".into());
        let start = pos(&w);
        w.push_input(0, input(1, 1.0, 0.0, std::f32::consts::FRAC_PI_2));
        w.step();
        let end = pos(&w);
        assert!((end[2] - start[2] + MOVE_SPEED / TICK_RATE as f32).abs() < 1e-4);
    }

    #[test]
    fn diagonal_is_normalized() {
        let mut w = World::default();
        w.add_player(0, "a".into());
        let start = pos(&w);
        w.push_input(0, input(1, 1.0, 1.0, 0.0));
        w.step();
        let end = pos(&w);
        let d = ((end[0] - start[0]).powi(2) + (end[2] - start[2]).powi(2)).sqrt();
        assert!((d - MOVE_SPEED / TICK_RATE as f32).abs() < 1e-4);
    }

    #[test]
    fn queue_applies_one_per_tick_and_drops_stale() {
        let mut w = World::default();
        w.add_player(0, "a".into());
        w.push_input(0, input(2, 0.0, 1.0, 0.0));
        w.push_input(0, input(1, 0.0, 1.0, 0.0)); // stale
        w.push_input(0, input(3, 0.0, 1.0, 0.0));
        w.step();
        assert_eq!(w.player(0).unwrap().last_input_seq, 2);
        w.step();
        assert_eq!(w.player(0).unwrap().last_input_seq, 3);
        // Empty queue repeats the last input without advancing the ack.
        let before = pos(&w);
        w.step();
        assert_eq!(w.player(0).unwrap().last_input_seq, 3);
        assert!(pos(&w)[2] < before[2]);
    }

    #[test]
    fn queue_overflow_keeps_newest() {
        let mut w = World::default();
        w.add_player(0, "a".into());
        for seq in 1..=10 {
            w.push_input(0, input(seq, 0.0, 0.0, 0.0));
        }
        w.step();
        assert_eq!(w.player(0).unwrap().last_input_seq, 7);
    }

    #[test]
    fn clamps_to_arena() {
        let mut w = World::default();
        w.add_player(0, "a".into());
        for seq in 1..=1000 {
            w.push_input(0, input(seq, 0.0, 1.0, 0.0));
            w.step();
        }
        assert_eq!(pos(&w)[2], -ARENA_HALF_SIZE);
    }
}
