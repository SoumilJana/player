//! The profile, the library (likes and playlists), audio quality and storage, as the window shows them.

use std::rc::Rc;

use mote_core::music::{Quality, Song};
use mote_core::store::library::Library;
use mote_core::store::profiles::{ACCENTS, PROFILE_PROMISE, Profile};
use mote_core::store::settings::{QualitySetting, Settings};
use mote_core::store::{data_dir, now_secs};
use slint::{Color, ComponentHandle, Model, ModelRc, SharedString, VecModel};

use crate::{App, CollectionRow, ProfileRow, SongRow, Theme, row, with_app};

fn colour(rgb: u32) -> Color {
    Color::from_rgb_u8((rgb >> 16) as u8, (rgb >> 8) as u8, rgb as u8)
}

fn accent_index(rgb: u32) -> i32 {
    ACCENTS.iter().position(|&a| a == rgb).unwrap_or(0) as i32
}

/// Sets up the profile parts of the window, then opens the profile used last, or asks who's listening.
pub fn start(app: &Rc<App>) {
    let w = &app.window;
    w.set_promise(PROFILE_PROMISE.into());
    w.set_accents(ModelRc::new(VecModel::from(
        ACCENTS.iter().map(|&a| colour(a)).collect::<Vec<_>>(),
    )));
    w.set_collections(ModelRc::from(Rc::clone(&app.collections_model)));
    w.set_collection_songs(ModelRc::from(Rc::clone(&app.collection_model)));
    w.set_playlist_choices(ModelRc::from(Rc::clone(&app.choices_model)));
    wire(app);

    // Songs heard long enough are counted, from the session's thread.
    let library = std::sync::Arc::clone(&app.library);
    app.session.set_on_played(move |song, secs| {
        if let Some(lib) = library.lock().unwrap_or_else(|e| e.into_inner()).as_ref()
            && let Err(e) = lib.record_play(&song, secs, now_secs())
        {
            eprintln!("couldn't count a play: {e}");
        }
    });
    // Autoplay leaves out songs heard in the last hours.
    let library = std::sync::Arc::clone(&app.library);
    app.session.set_heard_lately(move || {
        library
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .as_ref()
            .and_then(|lib| {
                lib.played_since(now_secs() - mote_core::autoplay::REST_SECS)
                    .ok()
            })
            .unwrap_or_default()
    });

    let last = app.profiles.borrow().last().cloned();
    match last {
        Some(p) => open_profile(app, &p),
        None => {
            show_profiles(app);
            w.set_profile_screen(true);
        }
    }
}

fn wire(app: &Rc<App>) {
    let w = &app.window;
    w.on_like_result(|i| {
        with_app(|app| {
            let song = app.results.borrow().get(i as usize).cloned();
            if let Some(song) = song {
                toggle_like(app, &song);
            }
        })
    });
    w.on_like_now(|| {
        with_app(|app| {
            if let Some(song) = app.session.status().song {
                toggle_like(app, &song);
            }
        })
    });
    w.on_like_in_collection(|i| {
        with_app(|app| {
            let song = app.collection.borrow().get(i as usize).cloned();
            if let Some(song) = song {
                toggle_like(app, &song);
            }
        })
    });
    w.on_playlist_for_result(|i| {
        with_app(|app| {
            let song = app.results.borrow().get(i as usize).cloned();
            if let Some(song) = song {
                ask_playlist(app, vec![song]);
            }
        })
    });
    w.on_playlist_for_now(|| {
        with_app(|app| {
            if let Some(song) = app.session.status().song {
                ask_playlist(app, vec![song]);
            }
        })
    });
    w.on_add_to_playlist(|i| {
        with_app(|app| {
            let id = app
                .playlists
                .borrow()
                .get(i as usize)
                .map(|p| (p.id, p.name.clone()));
            if let Some((id, name)) = id {
                add_pending(app, id, &name);
            }
        })
    });
    w.on_add_to_new_playlist(|name| {
        with_app(|app| {
            let made = with_library(app, |lib| lib.create_playlist(&name));
            if let Some(id) = made {
                let name = if name.trim().is_empty() {
                    "New playlist".into()
                } else {
                    name.trim().to_owned()
                };
                add_pending(app, id, &name);
            }
        })
    });

    w.on_open_library(|| with_app(|app| show_library(app, None)));
    w.on_select_collection(|i| with_app(|app| show_library(app, Some(i as usize))));
    w.on_play_collection(|start, shuffled| {
        with_app(|app| {
            let songs = app.collection.borrow().clone();
            if songs.is_empty() {
                return;
            }
            let shuffle_on = app.session.status().shuffle;
            if shuffled != shuffle_on && (shuffled || start == 0) {
                app.session.toggle_shuffle();
            }
            app.session.play(songs, start.max(0) as usize);
        })
    });
    w.on_move_in_collection(|from, to| {
        with_app(|app| {
            let Some(id) = selected_playlist(app) else {
                return;
            };
            let len = app.collection.borrow().len() as i32;
            if to < 0 || to >= len {
                return;
            }
            with_library(app, |lib| {
                lib.move_in_playlist(id, from as usize, to as usize)
            });
            show_library(app, None);
        })
    });
    w.on_remove_from_collection(|i| {
        with_app(|app| {
            let Some(id) = selected_playlist(app) else {
                return;
            };
            with_library(app, |lib| lib.remove_from_playlist(id, i as usize));
            show_library(app, None);
        })
    });
    w.on_create_playlist(|name| {
        with_app(|app| {
            if let Some(id) = with_library(app, |lib| lib.create_playlist(&name)) {
                // Show the new one.
                let at = with_library(app, |lib| lib.playlists())
                    .and_then(|ps| ps.iter().position(|p| p.id == id))
                    .unwrap_or(0);
                show_library(app, Some(at + 1));
            }
        })
    });
    w.on_rename_playlist(|name| {
        with_app(|app| {
            let Some(id) = selected_playlist(app) else {
                return;
            };
            with_library(app, |lib| lib.rename_playlist(id, &name));
            show_library(app, None);
        })
    });
    w.on_delete_playlist(|| {
        with_app(|app| {
            let Some(id) = selected_playlist(app) else {
                return;
            };
            with_library(app, |lib| lib.delete_playlist(id));
            show_library(app, Some(0));
        })
    });

    w.on_open_settings(|| with_app(show_settings));
    w.on_set_quality(|q| {
        with_app(|app| {
            let setting = match q {
                1 => QualitySetting::Fixed(Quality::High),
                2 => QualitySetting::Fixed(Quality::Normal),
                3 => QualitySetting::Fixed(Quality::Low),
                _ => QualitySetting::Auto,
            };
            app.settings.borrow_mut().quality = setting;
            save_settings(app);
            app.session.set_quality(setting);
            show_settings(app);
        })
    });
    w.on_set_autoplay(|on| {
        with_app(|app| {
            app.settings.borrow_mut().autoplay = on;
            save_settings(app);
            app.session.set_autoplay(on);
            show_settings(app);
        })
    });
    w.on_clear_history(|| {
        with_app(|app| {
            with_library(app, |lib| lib.clear_plays());
            show_settings(app);
        })
    });
    w.on_clear_covers(|| {
        with_app(|app| {
            crate::covers::cache().clear();
            show_settings(app);
        })
    });
    w.on_compact_library(|| {
        with_app(|app| {
            with_library(app, |lib| lib.compact());
            show_settings(app);
        })
    });

    w.on_choose_profile(|i| {
        with_app(|app| {
            let p = app.profiles.borrow().list().get(i as usize).cloned();
            if let Some(p) = p {
                open_profile(app, &p);
            }
        })
    });
    w.on_create_profile(|name, accent| {
        with_app(|app| {
            let rgb = ACCENTS[(accent.max(0) as usize).min(ACCENTS.len() - 1)];
            let made = app.profiles.borrow_mut().create(&name, rgb);
            match made {
                Ok(p) => open_profile(app, &p),
                Err(e) => app
                    .window
                    .set_status_text(format!("Couldn't make the profile: {e}").into()),
            }
        })
    });
    w.on_save_profile(|name, accent| {
        with_app(|app| {
            let Some(id) = app.profile.borrow().as_ref().map(|p| p.id.clone()) else {
                return;
            };
            let rgb = ACCENTS[(accent.max(0) as usize).min(ACCENTS.len() - 1)];
            let saved = app.profiles.borrow_mut().edit(&id, &name, rgb);
            if let Err(e) = saved {
                app.window
                    .set_status_text(format!("Couldn't save the profile: {e}").into());
            }
            let p = app.profiles.borrow().get(&id).cloned();
            if let Some(p) = p {
                show_profile(app, &p);
                *app.profile.borrow_mut() = Some(p);
            }
            show_profiles(app);
        })
    });
    w.on_delete_profile(|| {
        with_app(|app| {
            let Some(id) = app.profile.borrow().as_ref().map(|p| p.id.clone()) else {
                return;
            };
            close_profile(app);
            let deleted = app.profiles.borrow_mut().delete(&id);
            if let Err(e) = deleted {
                app.window
                    .set_status_text(format!("Couldn't delete the profile: {e}").into());
            }
            let next = app.profiles.borrow().last().cloned();
            match next {
                Some(p) => open_profile(app, &p),
                None => {
                    show_profiles(app);
                    app.window.set_profile_screen(true);
                }
            }
        })
    });
}

/// Runs `f` on the open library; a failure shows on the status line.
pub fn with_library<R>(
    app: &App,
    f: impl FnOnce(&mut Library) -> mote_core::store::library::Result<R>,
) -> Option<R> {
    let mut guard = app.library.lock().unwrap_or_else(|e| e.into_inner());
    let lib = guard.as_mut()?;
    match f(lib) {
        Ok(r) => Some(r),
        Err(e) => {
            app.window.set_status_text(format!("Library: {e}").into());
            None
        }
    }
}

fn open_profile(app: &Rc<App>, profile: &Profile) {
    close_profile(app);
    let folder = app.profiles.borrow().folder(&profile.id);
    match Library::open(&folder.join("library.db")) {
        Ok(mut lib) => {
            let settings = Settings::load(&folder);
            if settings.keep_plays_months > 0 {
                let before = now_secs() - i64::from(settings.keep_plays_months) * 30 * 86_400;
                if let Err(e) = lib.fold_plays(before) {
                    eprintln!("couldn't fold old plays: {e}");
                }
            }
            *app.liked.borrow_mut() = lib.liked_ids().unwrap_or_default();
            *app.library.lock().unwrap_or_else(|e| e.into_inner()) = Some(lib);
            app.session.set_quality(settings.quality);
            app.session.set_autoplay(settings.autoplay);
            app.session.player().set_volume(settings.volume / 100.0);
            app.window.set_volume(settings.volume);
            *app.settings.borrow_mut() = settings;
        }
        Err(e) => {
            app.window
                .set_status_text(format!("Couldn't open the library: {e}").into());
        }
    }
    crate::account::profile_opened(app, &folder);
    crate::remote::profile_opened(app, app.settings.borrow().remote_autostart);
    *app.folder.borrow_mut() = Some(folder);
    let _ = app.profiles.borrow_mut().set_last(&profile.id);
    *app.profile.borrow_mut() = Some(profile.clone());
    // The Settings page shows this profile's quality, autoplay and storage, not the last profile's.
    show_settings(app);
    show_profile(app, profile);
    show_profiles(app);
    app.window.set_profile_screen(false);
    refresh_likes(app);
    if app.window.get_page() == 3 {
        show_library(app, Some(0));
    }
}

/// Saves what the open profile keeps and closes its library.
pub fn close_profile(app: &App) {
    if app.profile.borrow().is_some() {
        app.settings.borrow_mut().volume = app.window.get_volume();
        save_settings(app);
    }
    app.library.lock().unwrap_or_else(|e| e.into_inner()).take();
    app.liked.borrow_mut().clear();
    crate::account::profile_closed(app);
    crate::remote::profile_closed(app);
    crate::import::reset(app);
    *app.profile.borrow_mut() = None;
}

pub fn save_settings(app: &App) {
    if let Some(folder) = app.folder.borrow().as_ref()
        && let Err(e) = app.settings.borrow().save(folder)
    {
        eprintln!("couldn't save settings: {e}");
    }
}

fn show_profile(app: &App, p: &Profile) {
    let w = &app.window;
    w.set_profile_name(p.name.as_str().into());
    w.set_profile_initial(p.initial().into());
    w.set_profile_accent(accent_index(p.accent));
    w.global::<Theme>().set_accent(colour(p.accent));
}

fn show_profiles(app: &App) {
    let current = app.profile.borrow().as_ref().map(|p| p.id.clone());
    let rows: Vec<ProfileRow> = app
        .profiles
        .borrow()
        .list()
        .iter()
        .map(|p| ProfileRow {
            name: p.name.as_str().into(),
            initial: p.initial().into(),
            accent: colour(p.accent),
            current: Some(&p.id) == current.as_ref(),
        })
        .collect();
    app.window.set_profiles(ModelRc::new(VecModel::from(rows)));
}

pub fn is_liked(app: &App, id: &str) -> bool {
    app.liked.borrow().contains(id)
}

pub fn toggle_like(app: &Rc<App>, song: &Song) {
    let liked = is_liked(app, &song.id);
    let done = if liked {
        with_library(app, |lib| lib.unlike(&song.id))
    } else {
        with_library(app, |lib| lib.like(song))
    };
    if done.is_none() {
        if app
            .library
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .is_none()
        {
            app.window.set_profile_screen(true);
        }
        return;
    }
    if liked {
        app.liked.borrow_mut().remove(&song.id);
    } else {
        app.liked.borrow_mut().insert(song.id.clone());
    }
    refresh_likes(app);
    // Liked songs is the list shown: it changes with each like.
    if app.window.get_page() == 3 && app.selected.get() == 0 {
        show_library(app, None);
    }
}

/// Puts the hearts right everywhere they show.
pub fn refresh_likes(app: &Rc<App>) {
    let liked = app.liked.borrow();
    let fix = |model: &VecModel<SongRow>, songs: &[Song]| {
        for (i, song) in songs.iter().enumerate() {
            if let Some(mut r) = model.row_data(i) {
                let l = liked.contains(&song.id);
                if r.liked != l {
                    r.liked = l;
                    model.set_row_data(i, r);
                }
            }
        }
    };
    fix(&app.results_model, &app.results.borrow());
    fix(&app.collection_model, &app.collection.borrow());
    crate::browse::fix_likes(app);
    let now = app.session.status().song;
    app.window
        .set_now_liked(now.is_some_and(|s| liked.contains(&s.id)));
}

/// Shows the library: `select` picks a list (0: Liked songs, then playlists); `None` keeps the one shown.
pub fn show_library(app: &Rc<App>, select: Option<usize>) {
    if let Some(i) = select {
        app.selected.set(i);
    }
    let playlists = with_library(app, |lib| lib.playlists()).unwrap_or_default();
    let liked_count = app.liked.borrow().len();
    if app.selected.get() > playlists.len() {
        app.selected.set(0);
    }
    let selected = app.selected.get();
    let mut rows = vec![CollectionRow {
        name: "Liked songs".into(),
        count: liked_count.to_string().into(),
        selected: selected == 0,
    }];
    rows.extend(playlists.iter().enumerate().map(|(i, p)| CollectionRow {
        name: p.name.as_str().into(),
        count: p.count.to_string().into(),
        selected: selected == i + 1,
    }));
    app.collections_model.set_vec(rows);

    let (title, songs, is_playlist) = if selected == 0 {
        (
            "Liked songs".to_owned(),
            with_library(app, |lib| lib.liked()).unwrap_or_default(),
            false,
        )
    } else {
        let p = &playlists[selected - 1];
        (
            p.name.clone(),
            with_library(app, |lib| lib.playlist(p.id)).unwrap_or_default(),
            true,
        )
    };
    app.window.set_collection_title(title.into());
    app.window.set_collection_is_playlist(is_playlist);
    app.collection_model.set_vec(
        songs
            .iter()
            .map(|s| row(s, false, is_liked(app, &s.id)))
            .collect::<Vec<_>>(),
    );
    *app.collection.borrow_mut() = songs;
    *app.playlists.borrow_mut() = playlists;
}

fn selected_playlist(app: &App) -> Option<i64> {
    let i = app.selected.get().checked_sub(1)?;
    app.playlists.borrow().get(i).map(|p| p.id)
}

/// Opens "Add to playlist" for `songs`.
pub fn ask_playlist(app: &Rc<App>, songs: Vec<Song>) {
    if app
        .library
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .is_none()
    {
        app.window.set_profile_screen(true);
        return;
    }
    let playlists = with_library(app, |lib| lib.playlists()).unwrap_or_default();
    app.choices_model.set_vec(
        playlists
            .iter()
            .map(|p| CollectionRow {
                name: p.name.as_str().into(),
                count: p.count.to_string().into(),
                selected: false,
            })
            .collect::<Vec<_>>(),
    );
    *app.playlists.borrow_mut() = playlists;
    let title = match songs.as_slice() {
        [one] => format!("Add “{}” to a playlist", one.title),
        many => format!("Add {} songs to a playlist", many.len()),
    };
    app.window.set_add_dialog_title(title.into());
    *app.pending.borrow_mut() = songs;
    app.window.set_add_dialog(true);
}

fn add_pending(app: &Rc<App>, id: i64, name: &str) {
    let songs = std::mem::take(&mut *app.pending.borrow_mut());
    app.window.set_add_dialog(false);
    if songs.is_empty() {
        return;
    }
    if with_library(app, |lib| lib.add_to_playlist(id, &songs)).is_some() {
        let what = match songs.as_slice() {
            [one] => format!("“{}”", one.title),
            many => format!("{} songs", many.len()),
        };
        app.window
            .set_status_text(format!("Added {what} to {name}").into());
    }
    if app.window.get_page() == 3 {
        show_library(app, None);
    }
}

pub fn show_settings(app: &Rc<App>) {
    let w = &app.window;
    let setting = app.settings.borrow().quality;
    w.set_quality(match setting {
        QualitySetting::Auto => 0,
        QualitySetting::Fixed(Quality::High) => 1,
        QualitySetting::Fixed(Quality::Normal) => 2,
        QualitySetting::Fixed(Quality::Low) => 3,
    });
    w.set_autoplay(app.settings.borrow().autoplay);
    show_quality_now(app);
    let folder = app.folder.borrow().as_ref().map_or_else(
        || data_dir().display().to_string(),
        |f| f.display().to_string(),
    );
    let text = match with_library(app, |lib| lib.counts()) {
        Some(c) => {
            let months = app.settings.borrow().keep_plays_months;
            let fold = if months > 0 {
                format!(" Plays older than {months} months are kept as monthly counts.")
            } else {
                String::new()
            };
            format!(
                "Your library takes {} on this computer: {} songs, {} liked, {} playlists, {} plays{}.{} Kept in {}.",
                size(c.bytes),
                c.songs,
                c.likes,
                c.playlists,
                c.plays,
                if c.folded > 0 {
                    format!(" (and {} months of older plays)", c.folded)
                } else {
                    String::new()
                },
                fold,
                folder
            )
        }
        None => format!("No profile open. Data is kept in {folder}."),
    };
    let covers = crate::covers::cache();
    let text = format!(
        "{text}

Covers saved on this computer: {} of {} at most (the ones used longest ago go first).",
        size(covers.size()),
        size(covers.cap())
    );
    w.set_storage_text(text.into());
}

/// "Auto · playing at Normal (70 kbps)", for the settings page.
pub fn show_quality_now(app: &App) {
    let s = app.session.status();
    let text = match s.stream {
        Some((q, kbps)) => format!("Playing now: {} quality, {kbps} kbps.", q.name()),
        None => "Nothing playing from the internet now.".to_owned(),
    };
    let text: SharedString = text.into();
    if app.window.get_quality_now() != text {
        app.window.set_quality_now(text);
    }
}

fn size(bytes: u64) -> String {
    match bytes {
        b if b >= 1 << 20 => format!("{:.1} MB", b as f64 / f64::from(1 << 20)),
        b if b >= 1 << 10 => format!("{} KB", b >> 10),
        b => format!("{b} bytes"),
    }
}
