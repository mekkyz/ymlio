//! Clicks, the wheel and dragging.

use super::*;

#[test]
fn clicks_choose_open_and_change() {
    let mut player = Player::new(SHOP);
    player.click_on("ports  8080");
    assert_eq!(player.here(), "services.web.ports");
    player.has("▸ ports");
    let row = 1 + u16::try_from(player.view.session.row).unwrap();
    player.click(5, row);
    player.has("▾ ports").has("[0]  8080:80");
    player.click(5, row);
    player.has("▸ ports");
    player.click_on("image  nginx");
    player.hurry();
    player.click_on("image  nginx");
    player.has("change services.web.image").press("<esc>");
    player.click_on("Europe");
    assert_eq!(player.here(), "services.web.environment.TZ");
    // a step of the path, and a key in the last line
    player.click_on("web › env");
    assert_eq!(player.here(), "services.web");
    player.click_on("/ find");
    player.has("names, values and comments");
    player.press("db");
    player.click_on("db");
    assert_eq!(player.here(), "services.db");
    assert!(matches!(player.view.mode, Mode::Look));
    player.click_on("? all keys");
    player.has("look around");
    player.click_on("esc close");
    player.has("shop.yml ›");
}

#[test]
fn a_click_in_a_line_finds_the_innermost_entry() {
    let mut player = Player::with(SHOP, (120, 24), Options::default());
    player.click_on("10m,");
    assert_eq!(player.here(), "x-logging.options.max-size");
    player.click_on("# The shop");
    player.click(100, 22);
}

#[test]
fn the_wheel_moves_the_side_below_it() {
    let text: String = (0..100).map(|number| format!("key{number}: {number}\n")).collect();
    let mut player = Player::new(&text);
    for _ in 0..4 {
        player.mouse(MouseEventKind::ScrollDown, 5, 5);
    }
    player.has("key12  12").has_not("key5  5");
    player.mouse(MouseEventKind::ScrollUp, 5, 5);
    for _ in 0..4 {
        player.mouse(MouseEventKind::ScrollDown, 60, 5);
    }
    assert_eq!(player.view.session.line, player.view.layout.text_top + 3);
    player.press("?");
    player.mouse(MouseEventKind::ScrollDown, 60, 5);
    player.press("<esc>i");
    player.mouse(MouseEventKind::ScrollDown, 60, 5);
    player.mouse(MouseEventKind::Moved, 60, 5);
}

#[test]
fn the_line_between_the_sides_can_be_dragged() {
    let mut player = Player::new(SHOP);
    let edge = player.view.layout.tree.end;
    player.mouse(MouseEventKind::Down(MouseButton::Left), edge, 5);
    player.mouse(MouseEventKind::Drag(MouseButton::Left), 45, 5);
    assert_eq!(player.view.layout.tree.end, 45);
    player.mouse(MouseEventKind::Drag(MouseButton::Left), 2, 5);
    assert_eq!(player.view.layout.tree.end, 16);
    player.mouse(MouseEventKind::Up(MouseButton::Left), 2, 5);
    player.mouse(MouseEventKind::Drag(MouseButton::Left), 50, 5);
    assert_eq!(player.view.layout.tree.end, 16);
}
