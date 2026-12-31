use clap::{Parser, Subcommand};
use comfy_table::Table;
use rusqlite::{params, Connection, Result as SqlResult};
use std::env;
use std::io::{self, Write};
use std::path::PathBuf;

#[derive(Parser)]
#[command(name = "money-track", about = "Personal cashflow CLI")]
struct Cli {
    #[command(subcommand)]
    command: Option<Commands>,
}

#[derive(Subcommand)]
enum Commands {
    /// Show current balance, totals, and last 7 days spending
    Status,
    /// Log salary or other income
    Income {
        amount: f64,
        #[arg(long, default_value = "salary")]
        note: String,
    },
    /// Log an expense
    Expense {
        amount: f64,
        #[arg(long, default_value = "general")]
        category: String,
        #[arg(long, default_value = "")]
        note: String,
    },
    /// Show recent entries in a table
    List {
        #[arg(long, default_value_t = 15)]
        limit: usize,
    },
    /// Delete a single entry by ID
    Delete { id: i64 },
    /// Wipe all entries and reset balance to 0
    Reset,
}

fn db_path() -> PathBuf {
    if let Ok(exe) = env::current_exe() {
        if let Some(dir) = exe.parent() {
            return dir.join("money_track.db");
        }
    }
    PathBuf::from("money_track.db")
}

fn open_db() -> SqlResult<Connection> {
    let conn = Connection::open(db_path())?;
    conn.execute_batch(
        "CREATE TABLE IF NOT EXISTS entries (
            id INTEGER PRIMARY KEY AUTOINCREMENT,
            kind TEXT NOT NULL CHECK(kind IN ('income', 'expense')),
            amount REAL NOT NULL,
            category TEXT NOT NULL,
            note TEXT NOT NULL,
            created_at TEXT NOT NULL DEFAULT (datetime('now', 'localtime'))
        );",
    )?;
    Ok(conn)
}

fn run_command(conn: &Connection, cmd: Commands) -> Result<(), Box<dyn std::error::Error>> {
    match cmd {
        Commands::Income { amount, note } => {
            conn.execute(
                "INSERT INTO entries (kind, amount, category, note) VALUES (?1, ?2, ?3, ?4)",
                params!["income", amount, "income", note],
            )?;
            println!("Logged income: +{amount:.2} ({note})");
        }
        Commands::Expense {
            amount,
            category,
            note,
        } => {
            conn.execute(
                "INSERT INTO entries (kind, amount, category, note) VALUES (?1, ?2, ?3, ?4)",
                params!["expense", amount, category, note],
            )?;
            println!("Logged expense: -{amount:.2} [{category}] {note}");
        }
        Commands::Status => {
            let total_income: f64 = conn.query_row(
                "SELECT COALESCE(SUM(amount), 0.0) FROM entries WHERE kind = 'income'",
                [],
                |r| r.get(0),
            )?;
            let total_expense: f64 = conn.query_row(
                "SELECT COALESCE(SUM(amount), 0.0) FROM entries WHERE kind = 'expense'",
                [],
                |r| r.get(0),
            )?;
            let balance = total_income - total_expense;

            let spent_7d: f64 = conn.query_row(
                "SELECT COALESCE(SUM(amount), 0.0)
                 FROM entries
                 WHERE kind = 'expense'
                   AND datetime(created_at) >= datetime('now', 'localtime', '-7 days')",
                [],
                |r| r.get(0),
            )?;

            println!("Balance:      {balance:.2}");
            println!("Total Income: {total_income:.2}");
            println!("Expenses:     {total_expense:.2}");
            println!("Last 7 Days:  {spent_7d:.2} (avg {:.2}/day)", spent_7d / 7.0);
        }
        Commands::List { limit } => {
            let mut stmt = conn.prepare(
                "SELECT id, kind, amount, category, note, created_at
                 FROM entries ORDER BY id DESC LIMIT ?1",
            )?;
            let rows = stmt.query_map(params![limit as i64], |r| {
                Ok((
                    r.get::<_, i64>(0)?,
                    r.get::<_, String>(1)?,
                    r.get::<_, f64>(2)?,
                    r.get::<_, String>(3)?,
                    r.get::<_, String>(4)?,
                    r.get::<_, String>(5)?,
                ))
            })?;

            let mut table = Table::new();
            table.set_header(["ID", "Type", "Amount", "Category", "Note", "Date"]);

            for row in rows {
                let (id, kind, amount, category, note, created_at) = row?;
                table.add_row([
                    id.to_string(),
                    kind,
                    format!("{amount:.2}"),
                    category,
                    note,
                    created_at,
                ]);
            }
            println!("{table}");
        }
        Commands::Delete { id } => {
            let deleted = conn.execute("DELETE FROM entries WHERE id = ?1", params![id])?;
            if deleted == 0 {
                println!("No entry found with ID {id}.");
            } else {
                println!("Deleted entry ID {id}.");
            }
        }
        Commands::Reset => {
            conn.execute_batch(
                "DELETE FROM entries;
                 DELETE FROM sqlite_sequence WHERE name = 'entries';",
            )?;
            println!("All entries cleared. Balance is now 0.00.");
        }
    }
    Ok(())
}

fn prompt(label: &str) -> io::Result<String> {
    print!("{label}");
    io::stdout().flush()?;
    let mut buf = String::new();
    io::stdin().read_line(&mut buf)?;
    Ok(buf.trim().to_string())
}

fn interactive_menu(conn: &Connection) -> Result<(), Box<dyn std::error::Error>> {
    loop {
        println!("\n=== Money Track ===");
        println!("1) Status");
        println!("2) Add Income");
        println!("3) Add Expense");
        println!("4) List Recent");
        println!("5) Delete Entry (by ID)");
        println!("6) Reset All Data (back to 0)");
        println!("7) Exit");

        match prompt("Choose (1-7): ")?.as_str() {
            "1" => run_command(conn, Commands::Status)?,
            "2" => {
                let amount: f64 = match prompt("Amount: ")?.parse() {
                    Ok(v) => v,
                    Err(_) => {
                        println!("Invalid number.");
                        continue;
                    }
                };
                let note = prompt("Note [salary]: ")?;
                let note = if note.is_empty() { "salary".into() } else { note };
                run_command(conn, Commands::Income { amount, note })?;
            }
            "3" => {
                let amount: f64 = match prompt("Amount: ")?.parse() {
                    Ok(v) => v,
                    Err(_) => {
                        println!("Invalid number.");
                        continue;
                    }
                };
                let category = prompt("Category [general]: ")?;
                let category = if category.is_empty() { "general".into() } else { category };
                let note = prompt("Note: ")?;
                run_command(conn, Commands::Expense { amount, category, note })?;
            }
            "4" => {
                let limit_str = prompt("Limit [15]: ")?;
                let limit = if limit_str.is_empty() {
                    15
                } else {
                    match limit_str.parse() {
                        Ok(v) => v,
                        Err(_) => {
                            println!("Invalid number.");
                            continue;
                        }
                    }
                };
                run_command(conn, Commands::List { limit })?;
            }
            "5" => {
                let id: i64 = match prompt("Entry ID to delete: ")?.parse() {
                    Ok(v) => v,
                    Err(_) => {
                        println!("Invalid ID.");
                        continue;
                    }
                };
                run_command(conn, Commands::Delete { id })?;
            }
            "6" => {
                let confirm = prompt("Type YES to delete everything and reset to 0: ")?;
                if confirm == "YES" {
                    run_command(conn, Commands::Reset)?;
                } else {
                    println!("Cancelled.");
                }
            }
            "7" => break,
            _ => println!("Invalid choice."),
        }
    }
    Ok(())
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let cli = Cli::parse();
    let conn = open_db()?;

    match cli.command {
        Some(cmd) => run_command(&conn, cmd)?,
        None => interactive_menu(&conn)?,
    }

    Ok(())
}