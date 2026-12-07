use std::path::Path;

use rusqlite::{Connection, OpenFlags};

fn open(path: &Path) -> Option<Connection> {
    if !path.is_file() {
        return None;
    }
    Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )
    .ok()
}

pub fn goal_of_conversation(root: &Path, conversation: &str) -> Option<String> {
    if conversation.trim().is_empty() {
        return None;
    }
    let conn = open(&root.join(".magnesium/state.sqlite"))?;
    let thread = format!(":claude:{conversation}");
    conn.query_row(
        "SELECT ls.goal FROM host_bindings hb JOIN learning_sessions ls ON ls.session_id = hb.session_id \
         WHERE substr(hb.host_thread_id, -length(?1)) = ?1 ORDER BY ls.updated_at_ms DESC LIMIT 1",
        [&thread],
        |row| row.get::<_, String>(0),
    )
    .ok()
    .filter(|goal| !goal.trim().is_empty())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_conversation_gets_its_own_lessons_goal_not_the_folders_last() {
        let dir = tempfile::tempdir().unwrap();
        let control = dir.path().join(".magnesium");
        std::fs::create_dir_all(&control).unwrap();
        assert_eq!(goal_of_conversation(dir.path(), "window-1"), None);
        let conn = Connection::open(control.join("state.sqlite")).unwrap();
        conn.execute_batch(
            "CREATE TABLE learning_sessions(session_id TEXT PRIMARY KEY, goal TEXT, updated_at_ms INTEGER);
             CREATE TABLE host_bindings(host_kind TEXT, host_thread_id TEXT, session_id TEXT, PRIMARY KEY(host_kind, host_thread_id));
             INSERT INTO learning_sessions VALUES('s-window', 'Continue', 1);
             INSERT INTO learning_sessions VALUES('s-terminal', 'Hypothesis tests from the terminal', 2);
             INSERT INTO host_bindings VALUES('claude', 'magnesium-h1:claude:window-1', 's-window');
             INSERT INTO host_bindings VALUES('claude', 'magnesium-h1:claude:terminal-7', 's-terminal');",
        )
        .unwrap();
        drop(conn);
        assert_eq!(
            goal_of_conversation(dir.path(), "window-1").as_deref(),
            Some("Continue")
        );
        assert_eq!(
            goal_of_conversation(dir.path(), "terminal-7").as_deref(),
            Some("Hypothesis tests from the terminal")
        );
        assert_eq!(goal_of_conversation(dir.path(), "window-2"), None);
        assert_eq!(goal_of_conversation(dir.path(), "1"), None);
        assert_eq!(goal_of_conversation(dir.path(), ""), None);
    }
}
