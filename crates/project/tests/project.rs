use std::fs;

use animwright_project::{Author, Mark, Project};

fn project() -> (tempfile::TempDir, Project) {
    let folder = tempfile::tempdir().unwrap();
    fs::write(folder.path().join("character.toml"), "model = 'a.glb'").unwrap();
    fs::write(folder.path().join("attack.toml"), "name = 'attack'\n[[key]]\nframe = 0\n").unwrap();
    let project = Project::open(folder.path()).unwrap();
    (folder, project)
}

#[test]
fn versions_are_kept_once_and_come_back() {
    let (folder, project) = project();
    let clip = folder.path().join("attack.toml");
    let first = fs::read_to_string(&clip).unwrap();
    assert_eq!(project.clips().unwrap(), ["attack.toml"]);
    assert_eq!(project.record("attack.toml", Author::Agent, "first try").unwrap(), 1);
    assert_eq!(project.record("attack.toml", Author::Agent, "looked again").unwrap(), 1);
    fs::write(&clip, format!("{first}# changed\n")).unwrap();

    // The change was never recorded, and going back must not lose it.
    let old = project.version_path("attack.toml", 1).unwrap();
    assert_eq!(project.replace("attack.toml", &old, Author::Person, "back to 1").unwrap(), 3);
    assert_eq!(fs::read_to_string(&clip).unwrap(), first);
    assert!(fs::read_to_string(project.version_path("attack.toml", 2).unwrap()).unwrap().contains("# changed"));
    let history = project.history("attack.toml").unwrap();
    assert_eq!(history.versions[0].note, "first try");
    assert_eq!(history.versions[2].by, Author::Person);
}

#[test]
fn marks_from_many_writers_are_all_kept() {
    let (_folder, project) = project();
    std::thread::scope(|s| {
        for frame in 0..20 {
            let project = &project;
            s.spawn(move || {
                let text = "more".into();
                let clip = "attack.toml".into();
                project.add_mark(Mark { id: 0, clip, frame, part: None, phase: None, text, answer: None }).unwrap()
            });
        }
    });
    let mut ids: Vec<u32> = project.marks().unwrap().iter().map(|m| m.id).collect();
    ids.sort();
    assert_eq!(ids, (1..=20).collect::<Vec<_>>());
    project.answer_mark(3, "done").unwrap();
    assert_eq!(project.marks().unwrap().iter().filter(|m| m.answer.is_some()).count(), 1);
}

#[test]
fn names_cannot_leave_the_folder() {
    let (_folder, project) = project();
    for bad in ["../attack.toml", "/etc/passwd.toml", "attack.txt"] {
        assert!(project.clip_path(bad).is_err(), "{bad}");
    }
}

#[test]
fn work_from_before_the_new_name_is_kept() {
    let (folder, project) = project();
    project.record("attack.toml", Author::Agent, "first try").unwrap();
    fs::rename(folder.path().join(".animwright"), folder.path().join(".aviato")).unwrap();
    // The list of recent characters only looks at the clips.
    assert_eq!(Project::glance(folder.path()).unwrap().clips().unwrap(), ["attack.toml"]);
    assert!(folder.path().join(".aviato").exists());
    let project = Project::open(folder.path()).unwrap();
    assert_eq!(project.history("attack.toml").unwrap().versions[0].note, "first try");
    assert!(!folder.path().join(".aviato").exists());
}
