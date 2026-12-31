//! Moving the folder of a vault keeps its drafts, history and sync connection in sight.
use sanukite::execute;
use serde_json::{Value, json};
use std::{
    fs,
    path::{Path, PathBuf},
};
use tempfile::{TempDir, tempdir};

struct Home {
    dir: TempDir,
    state: PathBuf,
}
impl Home {
    fn new() -> Self {
        let dir = tempdir().unwrap();
        // The vaults are not beside the state, as on a PC.
        let state = dir.path().join("app/state");
        fs::create_dir_all(&state).unwrap();
        fs::create_dir(dir.path().join("docs")).unwrap();
        Self { state, dir }
    }
    fn folder(&self, name: &str) -> PathBuf {
        let path = self.dir.path().join("docs").join(name);
        fs::create_dir_all(&path).unwrap();
        path
    }
    fn call(&self, root: &Path, mut r: Value) -> Value {
        r["root"] = json!(root);
        r["stateDir"] = json!(self.state);
        execute(&r).unwrap()
    }
    fn save(&self, root: &Path, text: &str) {
        let old = root.join("a.md").exists();
        let version = if old {
            self.call(root, json!({"op":"read","path":"a.md"}))["version"].clone()
        } else {
            json!("")
        };
        self.call(
            root,
            json!({"op":"save","path":"a.md","text":text,"version":version}),
        );
    }
    fn draft(&self, root: &Path, text: &str) {
        self.call(
            root,
            json!({"op":"draft","path":"a.md","version":"x","text":text}),
        );
    }
    fn drafts(&self, root: &Path) -> Vec<String> {
        self.call(root, json!({"op":"drafts"}))
            .as_array()
            .unwrap()
            .iter()
            .map(|draft| draft["text"].as_str().unwrap().to_owned())
            .collect()
    }
    fn from(&self, root: &Path) -> Vec<PathBuf> {
        serde_json::from_value(self.call(root, json!({"op":"movedFrom"}))).unwrap()
    }
}

#[test]
fn drafts_history_and_the_connection_follow_a_renamed_folder() {
    use sanukite_server::{Exposure, Server};
    let runtime = tokio::runtime::Builder::new_multi_thread()
        .worker_threads(2)
        .enable_all()
        .build()
        .unwrap();
    let data = tempdir().unwrap();
    let host = runtime
        .block_on(Server::bind(
            &data.path().join("server"),
            "127.0.0.1:0".parse().unwrap(),
            Exposure::Lan,
        ))
        .unwrap();
    let invite = host.first_invite.as_ref().unwrap().encode();
    runtime.spawn(host.serve());

    let home = Home::new();
    let old = home.folder("notes");
    let pair = home.call(&old, json!({"op":"pair","invite":invite,"device":"pc"}));
    let sync = json!({"op":"sync","credentials":pair["credentials"]});
    home.save(&old, "one");
    home.call(&old, sync.clone());
    home.save(&old, "two");
    home.draft(&old, "unsaved paragraph");
    assert_eq!(home.from(&old), Vec::<PathBuf>::new());

    let new = home.folder("archive").join("renamed");
    fs::rename(&old, &new).unwrap();
    assert_eq!(home.drafts(&new), ["unsaved paragraph"]);
    let history = home.call(&new, json!({"op":"history","path":"a.md"}));
    assert_eq!(history[0]["text"], "one");
    let status = home.call(&new, json!({"op":"status"}));
    assert_eq!(
        (&status["linked"], &status["pending"]),
        (&json!(true), &json!(1))
    );
    // The client moves its own settings and the credentials from here.
    assert_eq!(home.from(&new), [old.as_path()]);
    let draft = home.call(&new, json!({"op":"drafts"}))[0]["id"].clone();
    home.call(&new, json!({"op":"discard","id":draft}));
    assert_eq!(home.call(&new, sync)["sent"], 1);

    // A second move, and back to the first name.
    let next = new.with_file_name("again");
    fs::rename(&new, &next).unwrap();
    assert_eq!(home.from(&next), [new.as_path(), old.as_path()]);
    fs::rename(&next, &old).unwrap();
    assert_eq!(home.call(&old, json!({"op":"status"}))["linked"], true);
    assert_eq!(home.from(&old), [next.as_path(), new.as_path()]);
}

#[test]
fn a_new_folder_under_the_old_name_starts_empty() {
    let home = Home::new();
    let old = home.folder("notes");
    home.draft(&old, "private");
    let new = old.with_file_name("moved");
    fs::rename(&old, &new).unwrap();
    assert_eq!(home.drafts(&new), ["private"]);
    let other = home.folder("notes");
    assert!(home.drafts(&other).is_empty());
    home.draft(&other, "second vault");
    assert_eq!(home.drafts(&new), ["private"]);
    assert_eq!(home.drafts(&other), ["second vault"]);
    // Its settings are its own, and the moved vault must not take them.
    assert_eq!(home.from(&new), Vec::<PathBuf>::new());

    // Exchanging two names exchanges nothing else.
    let aside = old.with_file_name("aside");
    fs::rename(&new, &aside).unwrap();
    fs::rename(&other, &new).unwrap();
    fs::rename(&aside, &old).unwrap();
    assert_eq!(home.drafts(&old), ["private"]);
    assert_eq!(home.drafts(&new), ["second vault"]);
}

#[test]
fn a_copy_is_another_vault_and_a_replaced_folder_keeps_its_state() {
    let home = Home::new();
    let root = home.folder("notes");
    home.save(&root, "text");
    home.draft(&root, "original");
    let copy = home.folder("copy");
    fs::copy(root.join("a.md"), copy.join("a.md")).unwrap();
    assert!(home.drafts(&copy).is_empty());
    assert!(home.from(&copy).is_empty());

    // Restoring a backup puts another folder under the same path.
    fs::remove_dir_all(&root).unwrap();
    let keep = home.folder("so that the number is not used again");
    fs::rename(&copy, &root).unwrap();
    drop(keep);
    // "copy" was opened as a vault of its own, so its state comes along.
    assert!(home.drafts(&root).is_empty());
    fs::remove_dir_all(&root).unwrap();
    home.folder("one more");
    home.folder("notes");
    home.draft(&root, "after the restore");
    assert_eq!(home.drafts(&root), ["after the restore"]);
}

#[test]
fn state_from_earlier_versions_is_still_found() {
    let home = Home::new();
    let root = home.folder("notes");
    home.save(&root, "one");
    home.draft(&root, "from the last version");
    // Earlier versions kept no places.
    fs::remove_dir_all(home.state.join("places")).unwrap();
    assert_eq!(home.drafts(&root), ["from the last version"]);
    let new = root.with_file_name("renamed");
    fs::rename(&root, &new).unwrap();
    assert_eq!(home.drafts(&new), ["from the last version"]);
}

#[test]
fn a_vault_inside_the_app_follows_the_app_to_another_container() {
    let dir = tempdir().unwrap();
    let call = |app: &Path, mut r: Value| {
        r["root"] = json!(app.join("Vaults/Notes"));
        r["stateDir"] = json!(app.join("State"));
        execute(&r).unwrap()
    };
    let first = dir.path().join("container-1");
    fs::create_dir_all(first.join("Vaults/Notes")).unwrap();
    call(
        &first,
        json!({"op":"draft","path":"a.md","version":"x","text":"kept"}),
    );
    // An update or a restored device can copy the files, so that no number is the same.
    let second = dir.path().join("container-2");
    for entry in walk(&first) {
        let to = second.join(entry.strip_prefix(&first).unwrap());
        if entry.is_dir() {
            fs::create_dir_all(to).unwrap();
        } else {
            fs::copy(entry, to).unwrap();
        }
    }
    fs::remove_dir_all(&first).unwrap();
    assert_eq!(call(&second, json!({"op":"drafts"}))[0]["text"], "kept");
    assert_eq!(
        call(&second, json!({"op":"movedFrom"})),
        json!([first.join("Vaults/Notes")])
    );
}
fn walk(path: &Path) -> Vec<PathBuf> {
    let mut found = vec![path.to_owned()];
    let mut next = 0;
    while next < found.len() {
        if found[next].is_dir() {
            for entry in fs::read_dir(&found[next]).unwrap() {
                found.push(entry.unwrap().path());
            }
        }
        next += 1;
    }
    found
}
