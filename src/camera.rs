use glam::{Mat4, Vec3};
use std::f32::consts::{FRAC_PI_2, TAU};

const FOV: f32 = 42_f32.to_radians();

#[derive(Clone, Copy)]
pub struct Camera {
    target: Vec3,
    yaw: f32,
    pitch: f32,
    distance: f32,
}

impl Default for Camera {
    fn default() -> Self {
        Self {
            target: Vec3::ZERO,
            yaw: 0.56,
            pitch: 0.35,
            distance: 1.12 / (FOV * 0.5).sin(),
        }
    }
}

impl Camera {
    pub fn reset(&mut self) {
        *self = Self::default();
    }

    fn direction(&self) -> Vec3 {
        let (sin_yaw, cos_yaw) = self.yaw.sin_cos();
        let (sin_pitch, cos_pitch) = self.pitch.sin_cos();
        Vec3::new(sin_yaw * cos_pitch, sin_pitch, cos_yaw * cos_pitch)
    }

    pub fn position(&self) -> Vec3 {
        self.target + self.direction() * self.distance
    }

    pub fn view_projection(&self, aspect: f32) -> Mat4 {
        let vertical = 2.0 * ((FOV * 0.5).tan() / aspect.min(1.0)).atan();
        let projection = Mat4::perspective_rh(vertical, aspect, 0.01, 100.0);
        projection * Mat4::look_at_rh(self.position(), self.target, Vec3::Y)
    }

    pub fn rotate(&mut self, dx: f32, dy: f32) {
        let limit = FRAC_PI_2 - 0.001;
        self.yaw = (self.yaw - dx * TAU) % TAU;
        self.pitch = (self.pitch + dy * TAU).clamp(-limit, limit);
    }

    pub fn pan(&mut self, dx: f32, dy: f32) {
        let direction = self.direction();
        let right = Vec3::Y.cross(direction).normalize();
        let up = direction.cross(right);
        let span = 2.0 * (FOV * 0.5).tan() * self.distance;
        self.target += (up * dy - right * dx) * span;
    }

    pub fn zoom(&mut self, factor: f32) {
        if factor.is_finite() && factor > 0.0 {
            self.distance = (self.distance / factor).clamp(0.15, 60.0);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn orbit_poles_and_zoom_limits_are_finite_and_resettable() {
        let mut camera = Camera::default();
        let original = camera.view_projection(1.5);
        for delta in [-1.0, 1.0] {
            camera.rotate(0.1, delta);
            camera.pan(0.1, -0.2);
            camera.zoom(0.0001);
            camera.zoom(10000.0);
            assert!(camera.view_projection(0.6).is_finite());
        }
        camera.reset();
        assert_eq!(original, camera.view_projection(1.5));
    }
}
