//! Minimal ChronicleDB usage example.

use chronicle_common::Value;
use chronicle_db::Database;
use chronicle_test_support::temp_db_dir;

fn main() -> chronicle_common::Result<()> {
    let tmp = temp_db_dir();
    let path = tmp.db_path("example.cdb");
    let mut db = Database::open(&path)?;

    db.execute(
        "CREATE TABLE users (
            id INTEGER PRIMARY KEY,
            name TEXT NOT NULL,
            active BOOLEAN NOT NULL
        );",
    )?;
    db.execute("INSERT INTO users VALUES (1, 'Asha', true), (2, 'Bea', false);")?;

    let result = db.query("SELECT name FROM users WHERE active = true ORDER BY name;")?;
    assert_eq!(result.rows, vec![vec![Value::Text("Asha".into())]]);

    let joined = db.query(
        "SELECT u.name, COUNT(*) AS n
         FROM users u
         INNER JOIN users v ON u.id = v.id
         GROUP BY u.name
         ORDER BY u.name;",
    )?;
    println!("rows: {:?}", joined.rows);
    Ok(())
}
