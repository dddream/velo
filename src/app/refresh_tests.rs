use super::*;
use std::fs;

fn test_app(dir: &Path, settings: PathBuf, ctx: &egui::Context) -> VeloApp {
    let (mut config, store) = ConfigStore::open(settings);
    config.left_tabs[0].path = dir.to_string_lossy().into_owned();
    config.dual_pane = false;
    config.thumbnail_disk_cache = false;
    VeloApp::new(
        &eframe::CreationContext::_new_kittest(ctx.clone()),
        config,
        store,
        None,
    )
}

fn poll_until(app: &mut VeloApp, ctx: &egui::Context, mut done: impl FnMut(&TabState) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    loop {
        app.poll_background_events(ctx);
        let tab = app.left_pane.active();
        assert!(tab.error.is_none(), "{:?}", tab.error);
        if done(tab) {
            return;
        }
        assert!(Instant::now() < deadline, "refresh did not finish");
        std::thread::sleep(Duration::from_millis(5));
    }
}

#[test]
fn watched_changes_never_publish_an_intermediate_empty_frame() {
    let dir = std::env::temp_dir().join(format!(
        "velo-live-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    fs::create_dir(&dir).unwrap();
    let stable = dir.join("stable.txt");
    fs::write(&stable, b"stable").unwrap();
    let ctx = egui::Context::default();
    let mut app = test_app(&dir, dir.join("settings.toml"), &ctx);
    poll_until(&mut app, &ctx, |tab| {
        tab.can_refresh() && tab.visible_indices.len() == 1
    });
    app.left_pane.active_mut().select_row(0, false, false);
    let other = dir.join("other.txt");
    let event = || WatchEvent {
        dir: dir.clone(),
        changed_names: Some([std::ffi::OsString::from("other.txt")].into()),
    };
    for size in 1..=3 {
        fs::write(&other, vec![1u8; size]).unwrap();
        let generation = app.left_pane.active().scan_gen;
        app.watch_tx.send(event()).unwrap();
        app.watch_tx.send(event()).unwrap();
        app.last_watch_refresh = None;
        app.poll_background_events(&ctx);
        assert_eq!(app.left_pane.active().scan_gen, generation + 1);
        assert!(app.left_pane.active().is_loading);
        assert!(!app.left_pane.active().visible_indices.is_empty());
        poll_until(&mut app, &ctx, |tab| {
            assert_eq!(tab.primary_selected_entry().unwrap().path, stable);
            tab.can_refresh()
                && tab.visible_indices.len() == 2
                && tab
                    .entries
                    .iter()
                    .any(|e| e.path == other && e.size == size as u64)
        });
    }
    fs::remove_file(&other).unwrap();
    app.watch_tx.send(event()).unwrap();
    poll_until(&mut app, &ctx, |tab| {
        assert!(!tab.visible_indices.is_empty());
        tab.can_refresh() && tab.visible_indices.len() == 1
    });
    assert_eq!(
        app.left_pane
            .active()
            .primary_selected_entry()
            .unwrap()
            .path,
        stable
    );
    if let Some(watcher) = app.left_watcher.take() {
        watcher.stop_and_join();
    }
    app.cancel_tab_jobs();
    drop(app);
    fs::remove_file(stable).unwrap();
    fs::remove_dir(dir).unwrap();
}

#[test]
fn large_refresh_waits_for_current_filter_and_rejects_stale_batches() {
    let dir = std::env::temp_dir().join(format!(
        "velo-sort-{}-{:?}",
        std::process::id(),
        std::thread::current().id()
    ));
    fs::create_dir(&dir).unwrap();
    let stable = dir.join("stable.txt");
    fs::write(&stable, b"stable").unwrap();
    let ctx = egui::Context::default();
    let mut app = test_app(&dir, dir.join("settings.toml"), &ctx);
    poll_until(&mut app, &ctx, |tab| {
        tab.can_refresh() && tab.visible_indices.len() == 1
    });
    let tab = app.left_pane.active_mut();
    let old = Arc::clone(&tab.entries);
    tab.begin_refresh();
    tab.scan_gen += 1;
    let id = tab.id;
    let gen = tab.scan_gen;
    let send_batch = |gen, entries| {
        app.scan_tx
            .send(ScanEvent::Batch {
                pane: PaneId::Left,
                tab_id: id,
                gen,
                entries,
            })
            .unwrap()
    };
    send_batch(gen - 1, old.as_ref().clone());
    for batch in 0..3 {
        let items = (0..1000)
            .map(|i| {
                let mut e = old[0].clone();
                e.name = format!("data-{batch}-{i}.txt");
                e.path = dir.join(&e.name);
                e
            })
            .collect();
        send_batch(gen, items);
    }
    app.poll_background_events(&ctx);
    let tab = app.left_pane.active_mut();
    assert!(Arc::ptr_eq(&tab.entries, &old));
    assert_eq!(tab.visible_indices, [0]);
    assert_eq!(tab.refresh.as_ref().unwrap().len(), 3000);
    tab.filter_query = "data-2-999".to_owned();
    app.scan_tx
        .send(ScanEvent::Finished {
            pane: PaneId::Left,
            tab_id: id,
            gen,
            elapsed_ms: 30.0,
        })
        .unwrap();
    poll_until(&mut app, &ctx, |tab| {
        assert_eq!(tab.visible_indices.len(), 1);
        if !tab.can_refresh() {
            assert!(Arc::ptr_eq(&tab.entries, &old));
            return false;
        }
        true
    });
    let tab = app.left_pane.active();
    assert_eq!(tab.entries[tab.visible_indices[0]].name, "data-2-999.txt");
    if let Some(watcher) = app.left_watcher.take() {
        watcher.stop_and_join();
    }
    app.cancel_tab_jobs();
    drop(app);
    fs::remove_file(stable).unwrap();
    fs::remove_dir(dir).unwrap();
}
