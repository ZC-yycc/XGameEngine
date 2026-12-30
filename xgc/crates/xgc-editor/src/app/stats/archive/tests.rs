//! 校验摘要相符但语义矛盾的记录，也要在替换当前视图之前拒绝。
use super::*;
use crate::app::stats::{Camera, Frame};
use crate::scratch::Scratch;
use std::time::Duration;

fn capture() -> Recording<History> {
    let mut data = History::default();
    for id in [4, 9] {
        data.frames.push_back(Frame {
            id,
            scene: Some(Camera {
                stats: Default::default(),
                size: [640, 360],
            }),
            game: None,
            interval: None,
            submission: Duration::from_micros(id),
            gpu: None,
            assets: None,
            fixed: None,
            step: None,
            paused: false,
            models: 0,
            bytes: 0,
            budget: 4096,
            meshes: 0,
            skins: 0,
        });
    }
    data.selected = Some(1);
    Recording {
        origin: Origin {
            source: Source {
                project: Some("样例".into()),
                manifest: Some(content_digest(b"manifest")),
                scene: "scene.json".into(),
                dirty: false,
                generation: None,
            },
            editor: content_digest(b"editor"),
            adapter: "test".into(),
            timestamps: false,
            saved: 1,
        },
        data,
    }
}

#[test]
fn profile_archive_open_preserves_originating_view_after_failure() {
    let scratch = Scratch::new();
    let mut files = Library {
        directory: Some(scratch.0.clone()),
        opened: Some(capture()),
        ..Default::default()
    };
    for previous in [Page::Review, Page::Live] {
        let review = previous == Page::Review;
        files.page = previous;
        files.browse();
        files.open();
        assert!(files.error.is_some() && files.opened.is_some());
        files.back();
        assert_eq!(files.page == Page::Review, review);
    }
}

#[test]
fn profile_archive_check_frames_identity_and_lengths() {
    let raw = |r: Recording<History>| encode(r.origin, &r.data).unwrap();
    let valid = raw(capture());
    assert!(Recording::decode(&valid).is_ok());
    for i in [0, 4, 20, valid.len() - 1] {
        assert!(Recording::decode(&valid[..i]).is_err());
    }
    let corruptions: [fn(&mut Recording<History>); 8] = [
        |r| r.data.selected = Some(2),
        |r| r.data.frames[1].id = 4,
        |r| r.data.frames[1].paused = true,
        |r| r.data.frames[1].interval = Some(Duration::ZERO),
        |r| r.origin.source.manifest = None,
        |r| r.origin.editor = "old".into(),
        |r| r.data.frames[1].scene = None,
        |r| {
            r.data.frames[0].gpu = Some(Ok(super::super::device::Gpu {
                passes: Vec::new(),
                span: Duration::from_millis(1),
                wait: Duration::ZERO,
            }))
        },
    ];
    for change in corruptions {
        let mut record = capture();
        change(&mut record);
        assert_eq!(Recording::decode(&raw(record)).err(), Some(BAD));
    }
}

#[test]
fn profile_archive_never_creates_a_directory_in_a_project() {
    let project = crate::app::first_frame_tests::static_project();
    let dir = project.0.join("Editor/Profiler");
    assert!(destination(&dir, Some(&project.0)).is_err());
    assert!(destination(&dir, None).is_err());
    assert!(!project.0.join("Editor").exists());
    let safe = Scratch::new();
    let outside = safe.0.join("Profiler");
    assert!(destination(&outside, Some(&project.0)).is_ok());
    assert!(outside.is_dir());
}
