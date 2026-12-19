use super::*;

fn checkpoint() -> &'static [(&'static str, &'static str)] {
    let end = FUTURE_MIGRATIONS
        .iter()
        .position(|(name, _)| *name == FRESH_CHECKPOINT)
        .unwrap();
    &FUTURE_MIGRATIONS[..=end]
}

fn identifier(s: &str) -> String {
    format!("\"{}\"", s.replace('"', "\"\""))
}

fn clock(conn: &Connection) -> String {
    conn.query_row("SELECT quote(datetime('now'))", [], |r| r.get(0))
        .unwrap()
}

fn export_baseline(conn: &Connection, started: &str) -> rusqlite::Result<String> {
    let mut schema = conn.prepare(
        "SELECT s.type,s.name,s.sql FROM sqlite_schema s WHERE s.sql IS NOT NULL
         AND s.name NOT GLOB 'sqlite_*' AND s.name<>'_migrations' AND NOT EXISTS
         (SELECT 1 FROM pragma_table_list t WHERE t.schema='main' AND t.name=s.tbl_name AND t.type='shadow')
         ORDER BY CASE s.type WHEN 'table' THEN 0 WHEN 'index' THEN 1 WHEN 'view' THEN 2 ELSE 3 END,s.rowid",
    )?;
    let objects: Vec<(String, String, String)> = schema
        .query_map([], |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?)))?
        .collect::<Result<_, _>>()?;
    let mut statements = vec![String::from(
        "-- Fresh databases only. Generated from the v168 migration chain.\n-- Regenerate with the ignored regenerate_fresh_v168_baseline test.\n",
    )];
    let mut triggers = Vec::new();
    let mut seeds = Vec::new();
    let finished = clock(conn);
    for (kind, name, sql) in objects {
        let ddl = format!("{};\n", sql.trim().replace("\r\n", "\n"));
        if kind == "trigger" {
            // Preserve creation order when multiple triggers share an event.
            triggers.push(ddl);
            continue;
        }
        statements.push(ddl);
        if kind != "table" {
            continue;
        }
        let columns: Vec<(String, Option<String>)> = conn
            .prepare("SELECT name,dflt_value FROM pragma_table_info(?1) ORDER BY cid")?
            .query_map([&name], |r| Ok((r.get(0)?, r.get(1)?)))?
            .collect::<Result<_, _>>()?;
        let names: Vec<_> = columns.iter().map(|(name, _)| identifier(name)).collect();
        let quoted = names
            .iter()
            .map(|name| format!("quote({name})"))
            .collect::<Vec<_>>()
            .join(",");
        let table = identifier(&name);
        let mut statement = conn.prepare(&format!("SELECT {quoted} FROM {table}"))?;
        let mut rows = statement.query([])?;
        while let Some(row) = rows.next()? {
            let mut cells = Vec::with_capacity(names.len());
            for (i, (name, default)) in columns.iter().enumerate() {
                let mut cell: String = row.get(i)?;
                // Fresh install timestamps must be produced by SQLite at install
                // time. A frozen timestamp from a stale snapshot fails parity.
                if name == "updated_at"
                    && default.as_deref() == Some("datetime('now')")
                    && cell.as_str() >= started
                    && cell <= finished
                {
                    cell = String::from("datetime('now')");
                }
                cells.push(cell);
            }
            seeds.push(format!(
                "INSERT INTO {table} ({}) VALUES ({});\n",
                names.join(", "),
                cells.join(", ")
            ));
        }
    }
    seeds.sort();
    statements.extend(seeds);
    statements.extend(triggers);
    Ok(statements.join("\n"))
}

fn migrated(conn: Connection, use_baseline: bool) -> (Connection, String, std::time::Duration) {
    conn.pragma_update(None, "journal_mode", "WAL").unwrap();
    conn.pragma_update(None, "synchronous", "NORMAL").unwrap();
    conn.pragma_update(None, "foreign_keys", true).unwrap();
    let started = clock(&conn);
    let timer = std::time::Instant::now();
    apply_migrations(&conn, checkpoint(), use_baseline).unwrap();
    (conn, started, timer.elapsed())
}

#[test]
fn fresh_v168_matches_all_incremental_schema_and_seeds() {
    let temp = tempfile::tempdir().unwrap();
    let (legacy, legacy_start, legacy_time) = migrated(
        Connection::open(temp.path().join("legacy.db")).unwrap(),
        false,
    );
    let (fresh, fresh_start, fresh_time) = migrated(
        Connection::open(temp.path().join("fresh.db")).unwrap(),
        true,
    );
    for (conn, started) in [(&legacy, legacy_start), (&fresh, fresh_start)] {
        let exported = export_baseline(conn, &started).unwrap();
        assert!(
            exported == FRESH_V168,
            "v168 SQL differs from the legacy chain starting at line {}",
            exported
                .lines()
                .zip(FRESH_V168.lines())
                .position(|(a, b)| a != b)
                .map_or(exported.lines().count() + 1, |i| i + 1)
        );
        assert_eq!(
            conn.query_row("SELECT count(*) FROM pragma_foreign_key_check", [], |r| {
                r.get::<_, usize>(0)
            })
            .unwrap(),
            0
        );
    }
    for sql in [
        "SELECT json_array(type,name,replace(sql,char(13)||char(10),char(10))) FROM sqlite_schema ORDER BY type,name",
        "SELECT json_array(id,name) FROM _migrations ORDER BY id",
        "SELECT json_array(name,seq) FROM sqlite_sequence ORDER BY name",
    ] {
        let values = |conn: &Connection| {
            conn.prepare(sql).unwrap().query_map([], |r| r.get::<_,String>(0)).unwrap()
                .collect::<Result<Vec<_>,_>>().unwrap()
        };
        assert!(values(&legacy) == values(&fresh), "v168 catalog differs for {sql}");
    }
    eprintln!(
        "file-backed v168 clean install, incremental {legacy_time:?}, baseline {fresh_time:?}"
    );
}

#[test]
fn learning_upgrade_preserves_ratings_and_applies_the_same_privacy_rules_as_fresh_installs() {
    let before = FUTURE_MIGRATIONS
        .iter()
        .position(|(name, _)| *name == "v186_memory_learning")
        .unwrap();
    for upgrade in [false, true] {
        let conn = Connection::open_in_memory().unwrap();
        conn.pragma_update(None, "foreign_keys", true).unwrap();
        if upgrade {
            apply_migrations(&conn, &FUTURE_MIGRATIONS[..before], true).unwrap();
        } else {
            run_migrations(&conn).unwrap();
        }
        conn.execute_batch(
            "INSERT INTO conversations(id,provider,model) VALUES('c','fixture','fixture');
             INSERT INTO messages(id,conversation_id,role,content) VALUES('a','c','assistant','ok');
             INSERT INTO user_memories(id,content) VALUES('manual','manual@example.org');
             INSERT INTO message_feedback(id,message_id,conversation_id,rating) VALUES('f','a','c',1);",
        ).unwrap();
        if upgrade {
            conn.execute("INSERT INTO learned_successes(id,user_query,response_summary,source_message_id,query_embedding)
               VALUES('old','legacy@example.org','ok','a',x'0000803f')",[]).unwrap();
        }
        run_migrations(&conn).unwrap();
        conn.execute(
            "INSERT INTO learned_successes(id,user_query,response_summary,source_message_id)
            VALUES('new','ask@example.org','reply@example.org','a')",
            [],
        )
        .unwrap();
        let row: (String, String, String, i32) = conn
            .query_row(
                "SELECT l.user_query,l.response_summary,m.content,f.rating FROM learned_successes l
             JOIN message_feedback f ON f.message_id=l.source_message_id
             JOIN user_memories m ON m.id='manual' WHERE l.id='new'",
                [],
                |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?)),
            )
            .unwrap();
        assert_eq!(
            row,
            (
                "[EMAIL]".into(),
                "[EMAIL]".into(),
                "manual@example.org".into(),
                1
            )
        );
    }
}

#[test]
fn markerless_existing_schema_preserves_user_rows_through_incrementals() {
    let conn = Connection::open_in_memory().unwrap();
    conn.execute_batch(V_INITIAL_CONSOLIDATED).unwrap();
    conn.execute("INSERT INTO conversations(id,title,provider,model) VALUES('kept','existing history','custom','test')",[]).unwrap();
    run_migrations(&conn).unwrap();
    let title: String = conn
        .query_row("SELECT title FROM conversations WHERE id='kept'", [], |r| {
            r.get(0)
        })
        .unwrap();
    assert_eq!(title, "existing history");
    let privacy_revision: String = conn
        .query_row(
            "SELECT revision FROM privacy_chat_state WHERE id=1",
            [],
            |r| r.get(0),
        )
        .unwrap();
    assert_ne!(
        privacy_revision, "initial",
        "existing rows need the upgrade privacy backfill"
    );
}

#[test]
#[ignore = "explicitly regenerate the checked-in SQL from the v168 legacy migration chain"]
fn regenerate_fresh_v168_baseline() {
    let (conn, started, _) = migrated(Connection::open_in_memory().unwrap(), false);
    let sql = export_baseline(&conn, &started).unwrap();
    let path =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("src/migrations/v168_fresh.sql");
    std::fs::write(path, sql).unwrap();
}

#[test]
fn verified_existing_files_reopen_without_reading_legacy_histories() {
    use rusqlite::hooks::{AuthAction, AuthContext, Authorization};
    let temp = tempfile::tempdir().unwrap();
    let path = temp.path().join("verified.db");
    let old = &FUTURE_MIGRATIONS[..FUTURE_MIGRATIONS
        .iter()
        .position(|(n, _)| *n == VERIFIED_LEGACY_REPAIRS)
        .unwrap()];
    apply_migrations(&Connection::open(&path).unwrap(), old, true).unwrap();
    run_migrations(&Connection::open(&path).unwrap()).unwrap();
    for _ in 0..2 {
        let mut conn = Connection::open(&path).unwrap();
        conn.authorizer(Some(|context: AuthContext<'_>| match context.action {
            AuthAction::Read { table_name, .. }
                if table_name.starts_with("workflow_")
                    || table_name.starts_with("vector_store_") =>
            {
                Authorization::Deny
            }
            AuthAction::Pragma {
                pragma_name: "table_info",
                pragma_value:
                    Some("embeddings" | "workflow_automation_runs" | "vector_store_receipts"),
            } => Authorization::Deny,
            _ => Authorization::Allow,
        }))
        .unwrap();
        run_migrations(&conn).unwrap();
    }
}

#[test]
#[ignore = "measure physical database reopens with a populated workflow history"]
fn benchmark_verified_workflow_reopen() {
    let temp = tempfile::tempdir().unwrap();
    let previous = &FUTURE_MIGRATIONS[..FUTURE_MIGRATIONS
        .iter()
        .position(|(n, _)| *n == VERIFIED_LEGACY_REPAIRS)
        .unwrap()];
    let old = temp.path().join("history-v173.db");
    let new = temp.path().join("history-upgraded.db");
    let conn = Connection::open(&old).unwrap();
    conn.execute_batch(
        "PRAGMA journal_mode=WAL; PRAGMA foreign_keys=ON; PRAGMA synchronous=NORMAL;",
    )
    .unwrap();
    apply_migrations(&conn, previous, true).unwrap();
    conn.execute_batch("BEGIN;
        INSERT INTO workflow_automations(id,name,workflow_template_id,prompt,trigger_json,trigger_kind)
            VALUES('history','History','report_brief','Run.','{}','schedule');
        INSERT INTO workflow_automation_schedule_configs(automation_id,config_json) VALUES('history','{}');
        WITH RECURSIVE numbers(i) AS (VALUES(1) UNION ALL SELECT i+1 FROM numbers WHERE i<20000)
        INSERT INTO workflow_automation_occurrences(id,automation_id,definition_revision,scheduled_for,status)
            SELECT printf('occurrence-%05d',i),'history',1,printf('%08d',i),'completed' FROM numbers;
        INSERT INTO workflow_automation_runs(id,automation_id,occurrence_id,status)
            SELECT id,'history',id,'completed' FROM workflow_automation_occurrences;
        COMMIT;").unwrap();
    apply_migrations(&conn, previous, true).unwrap();
    drop(conn);
    std::fs::copy(&old, &new).unwrap();
    for (label, path, chain) in [("v173", &old, previous), ("v174", &new, FUTURE_MIGRATIONS)] {
        let mut samples = Vec::new();
        for _ in 0..3 {
            let start = std::time::Instant::now();
            let db = Connection::open(path).unwrap();
            db.execute_batch("PRAGMA foreign_keys=ON; PRAGMA synchronous=NORMAL")
                .unwrap();
            apply_migrations(&db, chain, true).unwrap();
            samples.push(start.elapsed());
        }
        eprintln!("{label}, 20,000 occurrences and 20,000 runs; opens 1/2/3 {samples:?}");
    }
}
