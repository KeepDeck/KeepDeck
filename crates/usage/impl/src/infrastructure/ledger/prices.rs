//! The price journal as it lies in the store.

use rusqlite::{params, Connection, Row, Transaction};

use keepdeck_sqlite::Result;

use super::store::{json, readable};
use super::LOG;
use crate::domain::catalogue::{self, SeedHistory};
use crate::domain::pricing::{Journal, Price, PriceRow, Rates, Tier};

/// The source the shipped history's rows are journaled under.
const SEED: &str = "seed";
/// The one of rows looked up since.
pub(super) const CATALOGUE: &str = "models.dev";

pub fn journal(conn: &Connection) -> Result<Journal> {
    Ok(Journal::new(rows(conn, None)?, catalogue::makers().to_vec(), catalogue::aliases().clone()))
}

/// The journal's rows — all of them, or those one source wrote. One that
/// cannot be read is left out: its model goes without that price, and the
/// rest is served.
pub(super) fn rows(conn: &Connection, source: Option<&str>) -> Result<Vec<PriceRow>> {
    let mut statement = conn.prepare(
        "SELECT model, effective_from, name, input, output, cache_read, cache_write, cache_write_1h, modes, tiers
           FROM price WHERE ?1 IS NULL OR source = ?1 ORDER BY model, effective_from",
    )?;
    let mut found = statement.query([source])?;
    let mut rows = Vec::new();
    while let Some(row) = found.next()? {
        match price(row) {
            Some(price) => rows.push(price),
            None => log::warn!(target: LOG, "a price cannot be read: {:?}, from {:?}", row.get_ref(0)?, row.get_ref(1)?),
        }
    }
    Ok(rows)
}

fn price(row: &Row<'_>) -> Option<PriceRow> {
    let rates = Rates {
        input: row.get(3).ok()?,
        output: row.get(4).ok()?,
        cache_read: row.get(5).ok()?,
        cache_write: row.get(6).ok()?,
        cache_write_1h: row.get(7).ok()?,
    };
    let price = Price { rates, modes: readable(row, 8)?, tiers: readable::<Vec<Tier>>(row, 9)? };
    Some(PriceRow { model: row.get(0).ok()?, from: row.get(1).ok()?, name: row.get(2).ok()?, price })
}

/// Add a row, unless one of the same model and start is there: that one
/// stays as it is. How many were added.
pub(super) fn insert(tx: &Transaction<'_>, row: &PriceRow, source: &str, captured_at: f64) -> Result<usize> {
    let rates = &row.price.rates;
    let insert = "INSERT OR IGNORE INTO price
                      (model, effective_from, captured_at, source, name, input, output, cache_read, cache_write, cache_write_1h, modes, tiers)
                  VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12)";
    let (modes, tiers) = (json(&row.price.modes)?, json(&row.price.tiers)?);
    let row = params![
        row.model, row.from, captured_at, source, row.name, rates.input, rates.output, rates.cache_read, rates.cache_write, rates.cache_write_1h, modes, tiers
    ];
    Ok(tx.prepare_cached(insert)?.execute(row)?)
}

/// Make the shipped history the journal's up to the moment it reaches. It is
/// models.dev's own, read back out of its git log, so it outranks what an
/// older build shipped — a row it corrected is replaced, one it no longer
/// holds is dropped — and what was looked up before that moment: the same
/// history, dated by when it was fetched rather than made, and without the
/// corrections made since. What was looked up after it stays. How many rows
/// were added or dropped.
pub fn adopt(conn: &mut Connection, seed: &SeedHistory, captured_at: f64) -> Result<usize> {
    let superseded = "SELECT COUNT(*) FROM price WHERE source <> ?1 AND effective_from <= ?2";
    let superseded: i64 = conn.query_row(superseded, params![SEED, seed.until], |r| r.get(0))?;
    // A start a later catalogue row holds is the catalogue's; the seed's row
    // for it can never be written, so it is no difference either.
    let taken: Vec<(String, f64)> = conn
        .prepare("SELECT model, effective_from FROM price WHERE source <> ?1 AND effective_from > ?2")?
        .query_map(params![SEED, seed.until], |r| Ok((r.get(0)?, r.get(1)?)))?
        .collect::<rusqlite::Result<_>>()?;
    let free = |row: &&PriceRow| !taken.iter().any(|(model, from)| *model == row.model && *from == row.from);
    let mut shipped: Vec<PriceRow> = seed.rows.iter().filter(free).cloned().collect();
    shipped.sort_by(|a, b| a.model.cmp(&b.model).then(a.from.total_cmp(&b.from)));
    let held = rows(conn, Some(SEED))?;
    if held == shipped && superseded == 0 {
        return Ok(0);
    }
    let changed = held.iter().filter(|row| !shipped.contains(row)).count()
        + shipped.iter().filter(|row| !held.contains(row)).count()
        + superseded as usize;
    let tx = conn.transaction()?;
    tx.execute("DELETE FROM price WHERE source = ?1 OR effective_from <= ?2", params![SEED, seed.until])?;
    for row in &shipped {
        insert(&tx, row, SEED, captured_at)?;
    }
    tx.commit()?;
    Ok(changed)
}
