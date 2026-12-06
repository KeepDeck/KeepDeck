use super::{event_code, Reported};
use crate::{MouseAction, MouseButton};

fn reported(button: MouseButton, action: MouseAction) -> Reported {
    Reported {
        col: 1,
        row: 1,
        x: 0,
        y: 0,
        button,
        action,
        shift: false,
        alt: false,
        ctrl: false,
    }
}

#[test]
fn event_code_packs_button_action_and_modifiers() {
    let left = reported(MouseButton::Left, MouseAction::Down);
    assert_eq!(event_code(&left, true), 0);
    let all = Reported {
        shift: true,
        alt: true,
        ctrl: true,
        ..left
    };
    assert_eq!(event_code(&all, true), 4 | 8 | 16);
    let drag = reported(MouseButton::Middle, MouseAction::Move);
    assert_eq!(event_code(&drag, false), 1 | 32);
    let moved = reported(MouseButton::None, MouseAction::Move);
    assert_eq!(event_code(&moved, true), 3 | 32);
    let wheel_down = reported(MouseButton::Wheel, MouseAction::Down);
    assert_eq!(event_code(&wheel_down, false), 65);
}

#[test]
fn only_sgr_names_the_released_button() {
    let release = reported(MouseButton::Right, MouseAction::Up);
    assert_eq!(event_code(&release, true), 2);
    assert_eq!(event_code(&release, false), 3);
}
