//! Tests of the free space shown in the send dialog (`p`) and the device
//! panel (`P`): a warning when the book does not fit, never a refusal.

use exlibrust_core::{SizeEstimate, device::SPACE_MARGIN};

use super::{
    devices_tests::{copy, device, estimate_request, send_dialog},
    update_tests::{loaded, press, screen},
    *,
};

const MIB: u64 = 1024 * 1024;

/// Answers the pending estimate: `estimated` bytes, `present` on the reader.
fn answer_estimate(app: &mut App, estimated: u64, present: bool, free: Option<u64>) {
    let (id, device, options) = estimate_request(app);
    app.on_response(Response::Estimate {
        id,
        device: device.key,
        options,
        estimate: Ok((
            SizeEstimate {
                original: 8 * MIB,
                estimated,
            },
            present,
        )),
        free,
    });
}

#[test]
fn test_send_dialog_shows_the_free_space_when_the_book_fits() {
    let mut app = send_dialog();
    answer_estimate(&mut app, 2 * MIB, false, Some(512 * MIB));
    let rendered = screen(&app, 100, 24);
    assert!(
        rendered.contains("about 2.0 MiB · 512.0 MiB free"),
        "{rendered}"
    );
    assert!(!rendered.contains("does not fit"), "{rendered}");
}

#[test]
fn test_send_dialog_warns_when_the_book_does_not_fit() {
    let mut app = send_dialog();
    // The margin counts: 2 MiB do not fit in 2.5 MiB.
    let free = 2 * MIB + SPACE_MARGIN / 2;
    answer_estimate(&mut app, 2 * MIB, false, Some(free));
    let rendered = screen(&app, 100, 24);
    assert!(
        rendered.contains("does not fit: 2.5 MiB free"),
        "{rendered}"
    );
    // Only a warning: the copy itself checks again.
    press(&mut app, KeyCode::Enter);
    let requests = app.take_requests();
    assert!(
        matches!(requests.as_slice(), [Request::Send { .. }]),
        "{requests:?}"
    );
}

#[test]
fn test_send_dialog_does_not_warn_for_a_book_already_there() {
    let mut app = send_dialog();
    answer_estimate(&mut app, 2 * MIB, true, Some(MIB));
    let rendered = screen(&app, 100, 24);
    assert!(rendered.contains("already on the e-reader"), "{rendered}");
    assert!(
        !rendered.contains("does not fit"),
        "nothing copied: {rendered}"
    );
    assert!(rendered.contains("1.0 MiB free"), "{rendered}");

    // Forced, it is copied again: then it must fit.
    press(&mut app, KeyCode::Char('f'));
    assert!(app.take_requests().is_empty(), "same estimate");
    let rendered = screen(&app, 100, 24);
    assert!(
        rendered.contains("does not fit: 1.0 MiB free"),
        "{rendered}"
    );
}

#[test]
fn test_send_dialog_forgets_the_free_space_of_the_previous_reader() {
    let mut app = send_dialog();
    answer_estimate(&mut app, 2 * MIB, false, Some(512 * MIB));
    press(&mut app, KeyCode::Char('j'));
    let Mode::Send(dialog) = &app.mode else {
        panic!("the send dialog");
    };
    assert_eq!(dialog.free, None);
    answer_estimate(&mut app, 2 * MIB, false, None);
    let rendered = screen(&app, 100, 24);
    assert!(!rendered.contains("free"), "unknown: {rendered}");
}

#[test]
fn test_device_panel_header_shows_the_free_space() {
    let mut app = loaded();
    press(&mut app, KeyCode::Char('P'));
    let kobo = device("KOBOeReader", "kobo");
    app.on_response(Response::Devices(vec![kobo.clone()]));
    app.take_requests();
    assert!(!screen(&app, 100, 24).contains(" free"), "still loading");

    app.on_response(Response::DeviceBooks {
        device: kobo.key.clone(),
        copies: vec![copy(1, "Alpha")],
        free: Some(3 * 1024 * MIB),
    });
    let rendered = screen(&app, 100, 24);
    assert!(rendered.contains("3.0 GiB free"), "{rendered}");

    app.on_response(Response::DeviceBooks {
        device: kobo.key,
        copies: Vec::new(),
        free: None,
    });
    assert!(!screen(&app, 100, 24).contains("GiB free"));
}
