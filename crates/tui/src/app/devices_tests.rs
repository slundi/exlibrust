//! Tests of the send dialog (`p`) and the device panel (`P`).

use std::path::PathBuf;

use exlibrust_core::{
    Device, DeviceCopy, DeviceProfile, SendOptions, SendOutcome, SendProgress, SendStage,
    SizeEstimate,
};

use super::{
    update_tests::{loaded, press, screen},
    *,
};

fn device(label: &str, preset: &str) -> Device {
    Device::new(
        PathBuf::from("/media").join(label),
        DeviceProfile::preset(preset).unwrap(),
    )
}

fn copy(id: i64, title: &str) -> DeviceCopy {
    DeviceCopy {
        book_id: BookId(id),
        title: Some(title.to_owned()),
        path: PathBuf::from(format!("Books/{title}.epub")),
        size: 3 * 1024 * 1024,
        sent_at: 0,
    }
}

/// App with the send dialog open on Alpha and two readers found.
fn send_dialog() -> App {
    let mut app = loaded();
    press(&mut app, KeyCode::Char('p'));
    assert_eq!(app.take_requests(), [Request::Devices]);
    app.on_response(Response::Devices(vec![
        device("KOBOeReader", "kobo"),
        device("Kindle", "kindle"),
    ]));
    app
}

fn estimate_request(app: &mut App) -> (BookId, Device, SendOptions) {
    match app.take_requests().as_slice() {
        [
            Request::Estimate {
                id,
                device,
                options,
            },
        ] => (*id, (**device).clone(), *options),
        other => panic!("expected an estimate request, got {other:?}"),
    }
}

#[test]
fn test_send_dialog_estimates_toggles_and_sends() {
    let mut app = send_dialog();
    let (id, kobo, options) = estimate_request(&mut app);
    assert_eq!((id, kobo.label.as_str()), (BookId(1), "KOBOeReader"));
    assert_eq!(options, SendOptions::default());
    assert!(screen(&app, 100, 24).contains("Estimating the size"));

    app.on_response(Response::Estimate {
        id,
        device: kobo.key.clone(),
        options,
        estimate: Ok((
            SizeEstimate {
                original: 8 * 1024 * 1024,
                estimated: 2 * 1024 * 1024,
            },
            true,
        )),
    });
    let rendered = screen(&app, 100, 24);
    assert!(rendered.contains("Send to an e-reader") && rendered.contains("Alpha"));
    assert!(rendered.contains("KOBOeReader") && rendered.contains("(kindle)"));
    assert!(rendered.contains("8.0 MiB → about 2.0 MiB"));
    assert!(rendered.contains("already on the e-reader"));
    assert!(rendered.contains("[x] o optimise images"));
    assert!(rendered.contains("o x f options"), "key hints");

    press(&mut app, KeyCode::Char('f'));
    assert!(
        app.take_requests().is_empty(),
        "force does not change the size"
    );
    assert!(!screen(&app, 100, 24).contains("already on the e-reader"));
    press(&mut app, KeyCode::Char('x'));
    let (_, _, options) = estimate_request(&mut app);
    assert!(options.remove_images && options.force && options.optimise);
    press(&mut app, KeyCode::Char('o'));
    let (_, _, options) = estimate_request(&mut app);
    assert!(!options.optimise);
    press(&mut app, KeyCode::Char('j'));
    let (_, kindle, _) = estimate_request(&mut app);
    assert_eq!(kindle.label, "Kindle");
    press(&mut app, KeyCode::Char('k'));
    let (_, kobo, options) = estimate_request(&mut app);

    press(&mut app, KeyCode::Enter);
    assert!(matches!(app.mode, Mode::Browse));
    match app.take_requests().as_slice() {
        [
            Request::Send {
                id,
                title,
                device,
                options: sent,
            },
        ] => {
            assert_eq!(
                (*id, title.as_str(), &**device),
                (BookId(1), "Alpha", &kobo)
            );
            assert_eq!(*sent, options);
        }
        other => panic!("expected a send, got {other:?}"),
    }
    assert!(screen(&app, 100, 12).contains("Sending: preparing…"));
    app.on_response(Response::SendProgress(SendProgress {
        stage: SendStage::Preparing,
        done: 2,
        total: 5,
    }));
    assert!(screen(&app, 100, 12).contains("Sending: preparing 2/5"));
    app.on_response(Response::SendProgress(SendProgress {
        stage: SendStage::Copying,
        done: 50,
        total: 200,
    }));
    assert!(screen(&app, 100, 12).contains("Sending: copying 25%"));

    press(&mut app, KeyCode::Char('p'));
    assert_eq!(
        app.status.as_ref().unwrap().text,
        "A send is already running"
    );
    assert!(matches!(app.mode, Mode::Browse));

    app.on_response(Response::Sent {
        title: "Alpha".into(),
        device: "KOBOeReader".into(),
        outcome: SendOutcome::Sent {
            path: PathBuf::from("/media/KOBOeReader/Books/Alpha.epub"),
            size: 1536,
        },
    });
    assert!(app.sending.is_none());
    assert_eq!(
        app.status.as_ref().unwrap().text,
        "Sent Alpha to KOBOeReader (1.5 KiB)"
    );
    app.on_response(Response::SendProgress(SendProgress {
        stage: SendStage::Copying,
        done: 1,
        total: 1,
    }));
    assert!(app.sending.is_none(), "late progress is ignored");
    app.on_response(Response::Sent {
        title: "Alpha".into(),
        device: "KOBOeReader".into(),
        outcome: SendOutcome::Unchanged {
            path: PathBuf::from("/media/KOBOeReader/Books/Alpha.epub"),
        },
    });
    assert_eq!(
        app.status.as_ref().unwrap().text,
        "Alpha is already on KOBOeReader"
    );
}

#[test]
fn test_send_dialog_reports_problems_and_ignores_stale_estimates() {
    let mut app = send_dialog();
    let (id, kobo, options) = estimate_request(&mut app);
    press(&mut app, KeyCode::Char('x'));
    estimate_request(&mut app);
    app.on_response(Response::Estimate {
        id,
        device: kobo.key.clone(),
        options,
        estimate: Err("stale".into()),
    });
    assert!(
        !screen(&app, 100, 24).contains("stale"),
        "answer for other options"
    );

    press(&mut app, KeyCode::Char('j'));
    let (id, kindle, options) = estimate_request(&mut app);
    app.on_response(Response::Estimate {
        id,
        device: kindle.key,
        options,
        estimate: Err("kindle cannot open epub books".into()),
    });
    assert!(screen(&app, 100, 24).contains("kindle cannot open epub books"));
    press(&mut app, KeyCode::Enter);
    assert!(matches!(app.mode, Mode::Send(_)), "nothing sent");
    assert_eq!(
        app.status.as_ref().unwrap().text,
        "kindle cannot open epub books"
    );

    press(&mut app, KeyCode::Char('r'));
    assert_eq!(app.take_requests(), [Request::Devices]);
    assert!(screen(&app, 100, 24).contains("Looking for e-readers"));
    app.on_response(Response::Devices(Vec::new()));
    assert!(app.take_requests().is_empty());
    assert!(screen(&app, 100, 24).contains("No e-reader found"));
    press(&mut app, KeyCode::Enter);
    assert_eq!(app.status.as_ref().unwrap().text, "No e-reader to send to");
    press(&mut app, KeyCode::Esc);
    assert!(matches!(app.mode, Mode::Browse));

    app.sending = Some(SendProgress {
        stage: SendStage::Copying,
        done: 0,
        total: 0,
    });
    app.on_response(Response::SendFailed("not enough space".into()));
    assert!(app.sending.is_none());
    assert!(app.status.as_ref().unwrap().error);

    let mut empty = App::default();
    press(&mut empty, KeyCode::Char('p'));
    assert_eq!(empty.status.as_ref().unwrap().text, "No book selected");
}

#[test]
fn test_device_panel_lists_switches_and_deletes() {
    let mut app = loaded();
    press(&mut app, KeyCode::Char('P'));
    assert_eq!(app.take_requests(), [Request::Devices]);
    assert!(screen(&app, 100, 24).contains("Looking for e-readers"));
    let kobo = device("KOBOeReader", "kobo");
    let boox = device("BOOX", "boox");
    app.on_response(Response::Devices(vec![kobo.clone(), boox.clone()]));
    assert_eq!(
        app.take_requests(),
        [Request::DeviceBooks(Box::new(kobo.clone()))]
    );
    assert!(screen(&app, 100, 24).contains("Loading…"));

    app.on_response(Response::DeviceBooks {
        device: boox.key.clone(),
        copies: vec![copy(9, "Stale")],
    });
    assert!(
        !screen(&app, 100, 24).contains("Stale"),
        "not the shown reader"
    );
    app.on_response(Response::DeviceBooks {
        device: kobo.key.clone(),
        copies: vec![copy(1, "Alpha"), copy(2, "Beta")],
    });
    let rendered = screen(&app, 100, 24);
    assert!(rendered.contains("E-readers") && rendered.contains("(1/2, Tab: next)"));
    assert!(rendered.contains("Books/Beta.epub · 3.0 MiB"));
    assert!(rendered.contains("d delete from the e-reader"), "key hints");

    press(&mut app, KeyCode::Char('j'));
    press(&mut app, KeyCode::Char('j'));
    press(&mut app, KeyCode::Char('d'));
    assert_eq!(
        app.take_requests(),
        [Request::RemoveFromDevice {
            id: BookId(2),
            device: Box::new(kobo.clone()),
        }]
    );
    assert_eq!(
        app.status.as_ref().unwrap().text,
        "Deleting Beta from KOBOeReader…"
    );
    app.on_response(Response::DeviceBooks {
        device: kobo.key.clone(),
        copies: vec![copy(1, "Alpha")],
    });
    assert_eq!(
        app.status.as_ref().unwrap().text,
        "Deleted Beta from the e-reader"
    );
    press(&mut app, KeyCode::Char('k'));

    press(&mut app, KeyCode::Tab);
    assert_eq!(
        app.take_requests(),
        [Request::DeviceBooks(Box::new(boox.clone()))]
    );
    app.on_response(Response::DeviceBooks {
        device: boox.key.clone(),
        copies: Vec::new(),
    });
    assert!(screen(&app, 100, 24).contains("No book sent from this library yet"));
    press(&mut app, KeyCode::Char('d'));
    assert!(app.take_requests().is_empty(), "nothing to delete");
    press(&mut app, KeyCode::BackTab);
    assert_eq!(app.take_requests(), [Request::DeviceBooks(Box::new(kobo))]);

    press(&mut app, KeyCode::Char('r'));
    assert_eq!(app.take_requests(), [Request::Devices]);
    app.on_response(Response::Devices(Vec::new()));
    assert!(screen(&app, 100, 24).contains("No e-reader found"));
    press(&mut app, KeyCode::Char('q'));
    assert!(matches!(app.mode, Mode::Browse) && !app.should_quit());
    app.on_response(Response::Devices(vec![boox]));
    assert!(
        app.take_requests().is_empty(),
        "answers after closing are ignored"
    );
}

#[test]
fn test_help_lists_the_send_keys() {
    let mut app = loaded();
    press(&mut app, KeyCode::Char('?'));
    let rendered = screen(&app, 100, 24);
    assert!(rendered.contains("send to an e-reader") && rendered.contains("books sent"));
}
