//! The mouse as in the other NCcreate products (Options > View): the right
//! button turns the view, the middle one pans. A right click still is one: it
//! reaches the commands when the button goes up where it went down. With Alt,
//! the right button is theirs from the start (to rotate a component).

use bevy::input::ButtonState;
use bevy::input::mouse::{AccumulatedMouseMotion, MouseButtonInput};
use bevy::prelude::*;
use bevy::window::PrimaryWindow;

use crate::state::Cad;
use crate::ui::UiLayout;

/// How far the mouse may go in a click.
const CLICK: f32 = 4.0;

/// The right button, held back.
#[derive(Default, Debug, PartialEq)]
pub enum Right {
    #[default]
    Up,
    /// Down, and how far the mouse went since.
    Down(f32),
    /// Given on as a click; it goes up in the next frame.
    Clicked,
}

/// What to do with the button of the program.
#[derive(Debug, PartialEq)]
enum Give {
    Nothing,
    Hide,
    Press,
    Release,
}

impl Right {
    /// One frame: the button went down where the view is, it went up, the
    /// mouse moved this far, or the window lost it.
    fn step(&mut self, down: bool, up: bool, moved: f32, lost: bool) -> Give {
        if *self == Right::Clicked {
            *self = Right::Up;
            if !down {
                return Give::Release;
            }
        }
        if down {
            *self = Right::Down(0.0);
        }
        let Right::Down(far) = self else { return Give::Nothing };
        *far += moved;
        let click = *far <= CLICK;
        if lost {
            *self = Right::Up;
        } else if up {
            *self = if click { Right::Clicked } else { Right::Up };
            if click {
                return Give::Press;
            }
        }
        Give::Hide
    }

    fn turns(&self) -> bool {
        matches!(self, Right::Down(far) if *far > CLICK)
    }
}

/// Does the right button turn the view?
pub fn right_turns() -> bool {
    !crate::prefs::get().middle_turns
}

#[allow(clippy::too_many_arguments)]
pub fn right_button(
    mut right: Local<Right>,
    mut events: MessageReader<MouseButtonInput>,
    mut buttons: ResMut<ButtonInput<MouseButton>>,
    keys: Res<ButtonInput<KeyCode>>,
    motion: Res<AccumulatedMouseMotion>,
    layout: Res<UiLayout>,
    window: Single<&Window, With<PrimaryWindow>>,
    mut cad: ResMut<Cad>,
) {
    let (mut down, mut up) = (false, false);
    for e in events.read().filter(|e| e.button == MouseButton::Right) {
        match e.state {
            ButtonState::Pressed => down = true,
            ButtonState::Released => up = true,
        }
    }
    let over = window.cursor_position().is_some_and(|c| layout.viewport.contains(c)) && !layout.pointer_over_ui;
    let ours = right_turns() && over && !cad.home && !cad.in_drawing && !keys.any_pressed([KeyCode::AltLeft, KeyCode::AltRight]);
    match right.step(down && ours, up, motion.delta.length(), !window.focused) {
        Give::Nothing => {}
        Give::Hide => buttons.reset(MouseButton::Right),
        Give::Press => {
            buttons.reset(MouseButton::Right);
            buttons.press(MouseButton::Right);
        }
        Give::Release => buttons.release(MouseButton::Right),
    }
    let turns = right.turns();
    if cad.right_drag != turns {
        cad.right_drag = turns;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn click_or_turn() {
        let mut r = Right::Up;
        // A click comes when the button goes up, for one frame.
        assert_eq!(r.step(true, false, 0.0, false), Give::Hide);
        assert_eq!(r.step(false, false, 2.0, false), Give::Hide);
        assert!(!r.turns());
        assert_eq!(r.step(false, true, 0.0, false), Give::Press);
        assert_eq!(r.step(false, false, 0.0, false), Give::Release);
        assert_eq!(r.step(false, false, 9.0, false), Give::Nothing);
        // A drag never is one.
        r.step(true, false, 0.0, false);
        r.step(false, false, 9.0, false);
        assert!(r.turns());
        assert_eq!(r.step(false, true, 0.0, false), Give::Hide);
        assert_eq!(r.step(false, false, 0.0, false), Give::Nothing);
        // Down and up within one frame.
        assert_eq!(r.step(true, true, 0.0, false), Give::Press);
        assert_eq!(r.step(false, false, 0.0, false), Give::Release);
        // The window went to the back with the button down.
        r.step(true, false, 9.0, false);
        r.step(false, false, 0.0, true);
        assert_eq!(r, Right::Up);
    }
}
