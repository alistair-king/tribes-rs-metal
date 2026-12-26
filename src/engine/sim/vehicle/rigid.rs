//! A vehicle as a body that turns. As in the original it weighs 1 and turns
//! equally well around every axis. Forces are divided by the mass before.
use crate::{
    collision::{Contact, Pose, V},
    engine::matrix::{self, Rotation},
};

/// Contacts closer than this push back.
pub(super) const TOUCH: f32 = 0.07;
/// Contacts approaching faster than this bounce.
const BOUNCE_SPEED: f32 = -0.5;
const STIFFNESS: f32 = 400.;
/// Rounds of bouncing off everything it touches.
const MOST_ROUNDS: usize = 32;

#[derive(Clone, Copy)]
pub(super) struct Rigid {
    pub position: V,
    pub turn: Rotation,
    pub velocity: V,
    /// Around each axis, in radians a second.
    pub spin: V,
    pub force: V,
    pub torque: V,
    pub bounce: f32,
    pub friction: f32,
}

impl Rigid {
    /// The directions right, forward and up.
    pub(super) fn axes(&self) -> [V; 3] {
        matrix::transpose(self.turn).map(|[x, y, z]| V(x, y, z))
    }
    pub(super) fn pose(&self) -> Pose {
        Pose {
            origin: self.position,
            axes: self.axes(),
        }
    }
    pub(super) fn point(&self, V(x, y, z): V) -> V {
        let [right, ahead, up] = self.axes();
        self.position + right * x + ahead * y + up * z
    }
    pub(super) fn velocity_at(&self, r: V) -> V {
        self.velocity + self.spin.cross(r)
    }
    pub(super) fn push(&mut self, r: V, impulse: V) {
        self.velocity = self.velocity + impulse;
        self.spin = self.spin + r.cross(impulse);
    }
    /// The push that changes the speed of a point by 1.
    fn weight(&self, r: V, way: V) -> f32 {
        1. / (1. + r.cross(way).cross(r).dot(way))
    }
    pub(super) fn advance(&mut self, time: f32) {
        self.position = self.position + self.velocity * time;
        self.velocity = self.velocity + self.force * time;
        let speed = self.spin.length();
        if speed > 0. {
            let V(x, y, z) = self.spin * (1. / speed);
            // Rotations turn the other way round.
            let by = matrix::rotation([x, y, z], -speed * time);
            self.turn = matrix::multiply(by, self.turn);
        }
        self.spin = self.spin + self.torque * time;
    }
    /// Bounce off whatever it moves into.
    pub(super) fn collide(&mut self, contacts: &[Contact]) -> bool {
        let mut hit = false;
        for _ in 0..MOST_ROUNDS {
            let mut again = false;
            for contact in contacts.iter().filter(|c| c.distance < TOUCH) {
                let r = contact.point - self.position;
                if self.velocity_at(r).dot(contact.normal) < BOUNCE_SPEED {
                    self.reflect(r, contact.normal);
                    again = true;
                }
            }
            if !again {
                break;
            }
            hit = true;
        }
        hit
    }
    fn reflect(&mut self, r: V, normal: V) {
        let velocity = self.velocity_at(r);
        let into = -velocity.dot(normal);
        let weight = self.weight(r, normal);
        let mut impulse = normal * ((1. + self.bounce) * into * weight);
        let slide = velocity + normal * into;
        let speed = slide.length();
        if speed > 0. {
            let back = slide * (-1. / speed);
            let grip = into * weight * self.friction * self.weight(r, back);
            impulse = impulse + back * grip;
        }
        self.push(r, impulse);
    }
    /// Keep a little distance from what it rests on.
    pub(super) fn rest(&mut self, contacts: &[Contact], time: f32) {
        let (mut push, mut turn) = (V::default(), V::default());
        for contact in contacts.iter().filter(|c| c.distance < TOUCH) {
            let r = contact.point - self.position;
            let velocity = self.velocity_at(r);
            let away = velocity.dot(contact.normal);
            if away <= BOUNCE_SPEED {
                continue;
            }
            let close = (TOUCH - contact.distance.max(0.)) / TOUCH;
            let force = close * close * self.weight(r, contact.normal) * STIFFNESS - 2. * away;
            let mut impulse = contact.normal * (force * time);
            let slide = velocity - contact.normal * away;
            let speed = slide.length();
            if force > 0. && speed > 0. {
                impulse = impulse - slide * (force * self.friction * time / speed);
            }
            push = push + impulse;
            turn = turn + r.cross(impulse);
        }
        self.velocity = self.velocity + push;
        self.spin = self.spin + turn;
    }
}
