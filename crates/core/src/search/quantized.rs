//! Flat SQ8 screening with conservative bounds and full-precision reranking.
//! The index is derived from embeddings and can always fall back to their bytes.
use super::{CosineQuery, VectorHit};
use crate::{db::Database, embed::vector_norm, error::CoreError};
use rusqlite::{functions::FunctionFlags, types::Value, Connection, OptionalExtension};
use std::collections::BinaryHeap;

// The signed-byte dot fits i32 even for the largest supported code. Other
// dimensions and unusual magnitudes keep the original floating-point path.
const MAX_DIM: usize = 65_536;
const MIN_ROWS: i64 = 1024;
const BATCH: usize = 128;

pub(crate) fn pack(vector: &[f32], norm: f32) -> Vec<u8> {
    if vector.is_empty() || vector.len() > MAX_DIM || !(1e-12..=1e12).contains(&norm) {
        return Vec::new();
    }
    let max = vector.iter().fold(0.0_f32, |max, v| max.max(v.abs()));
    let scale = (f64::from(max) / f64::from(norm) / 127.0) as f32;
    if !scale.is_finite() || scale <= 0.0 {
        return Vec::new();
    }
    let mut bytes = Vec::with_capacity(8 + vector.len());
    bytes.extend(scale.to_le_bytes());
    bytes.extend([0; 4]);
    let mut error = 0.0;
    for &v in vector {
        let unit = f64::from(v) / f64::from(norm);
        let code = (unit / f64::from(scale)).round().clamp(-127.0, 127.0) as i8;
        error += (unit - f64::from(code) * f64::from(scale)).powi(2);
        bytes.push(code as u8);
    }
    bytes[4..8].copy_from_slice(&(error.sqrt() as f32).next_up().to_le_bytes());
    bytes
}

pub(crate) fn register(conn: &Connection) -> rusqlite::Result<()> {
    conn.create_scalar_function(
        "nexa_sq8",
        1,
        FunctionFlags::SQLITE_UTF8
            | FunctionFlags::SQLITE_DETERMINISTIC
            | FunctionFlags::SQLITE_INNOCUOUS,
        |ctx| {
            let bytes = ctx.get_raw(0).as_blob()?;
            if !bytes.len().is_multiple_of(4) || bytes.len() > MAX_DIM * 4 {
                return Ok(Vec::new());
            }
            let vector = crate::embed::blob_to_vector(bytes);
            Ok(pack(&vector, vector_norm(&vector)))
        },
    )
}

pub(crate) fn run_backfill(
    path: &std::path::Path,
    owner: std::sync::Weak<std::sync::Mutex<Connection>>,
) -> rusqlite::Result<()> {
    use rusqlite::{ErrorCode, OpenFlags};
    use std::time::Duration;

    // Competing processes may hold the SQLite writer. Keep that wait off
    // the foreground connection's mutex and retry between small batches.
    let conn = Connection::open_with_flags(
        path,
        OpenFlags::SQLITE_OPEN_READ_WRITE | OpenFlags::SQLITE_OPEN_NO_MUTEX,
    )?;
    crate::private_database::unlock(&conn, path)?;
    conn.busy_timeout(Duration::from_millis(75))?;
    conn.execute_batch("PRAGMA foreign_keys=ON; PRAGMA synchronous=NORMAL;")?;
    register(&conn)?;
    while owner.strong_count() != 0 {
        let delay_ms = match backfill_batch(&conn) {
            Ok(0) => break,
            Ok(_) => 10,
            Err(error)
                if matches!(
                    error.sqlite_error_code(),
                    Some(ErrorCode::DatabaseBusy | ErrorCode::DatabaseLocked)
                ) =>
            {
                100
            }
            Err(error) => return Err(error),
        };
        std::thread::sleep(Duration::from_millis(delay_ms));
    }
    Ok(())
}

pub(crate) fn backfill_batch(conn: &Connection) -> rusqlite::Result<usize> {
    let tx = rusqlite::Transaction::new_unchecked(conn, rusqlite::TransactionBehavior::Immediate)?;
    let progress = tx.query_row(
        "SELECT next_chunk,next_model,last_chunk,last_model FROM embedding_search_backfill WHERE singleton=1",
        [],
        |r| Ok([r.get::<_, String>(0)?, r.get(1)?, r.get(2)?, r.get(3)?]),
    ).optional()?;
    if let Some(bounds) = progress {
        let following: Option<(String, String)> = tx
            .prepare_cached(
                "SELECT chunk_id,model FROM embeddings
                 WHERE (chunk_id,model) BETWEEN (?1,?2) AND (?3,?4)
                 ORDER BY chunk_id,model LIMIT 1 OFFSET 16",
            )?
            .query_row(rusqlite::params_from_iter(&bounds), |r| {
                Ok((r.get(0)?, r.get(1)?))
            })
            .optional()?;
        tx.prepare_cached(
            "INSERT INTO embedding_search_codes(model,chunk_id,code)
             SELECT e.model,e.chunk_id,nexa_sq8(e.vector) FROM embeddings e
             WHERE (e.chunk_id,e.model) BETWEEN (?1,?2) AND (?3,?4) ORDER BY e.chunk_id,e.model LIMIT 16
             ON CONFLICT(chunk_id,model) DO NOTHING",
        )?
        .execute(rusqlite::params_from_iter(&bounds))?;
        if let Some((chunk, model)) = following {
            tx.execute(
                "UPDATE embedding_search_backfill SET next_chunk=?1,next_model=?2 WHERE singleton=1",
                [chunk, model],
            )?;
        } else {
            tx.execute(
                "DELETE FROM embedding_search_backfill WHERE singleton=1",
                [],
            )?;
        }
        tx.commit()?;
        return Ok(1);
    }
    let updated = tx
        .prepare_cached(
            "UPDATE embedding_search_codes AS c SET code=(
        SELECT nexa_sq8(e.vector) FROM embeddings e WHERE e.chunk_id=c.chunk_id AND e.model=c.model)
        WHERE (c.model,c.chunk_id) IN (SELECT model,chunk_id FROM embedding_search_codes
             WHERE code IS NULL LIMIT 16)",
        )?
        .execute([])?;
    tx.commit()?;
    Ok(updated)
}

struct Code<'a> {
    scale: f64,
    error: f64,
    values: &'a [u8],
}

impl<'a> Code<'a> {
    fn unpack(bytes: &'a [u8]) -> Option<Self> {
        let (header, values) = bytes.split_at_checked(8)?;
        let scale = f32::from_le_bytes(header[..4].try_into().ok()?);
        let error = f32::from_le_bytes(header[4..].try_into().ok()?);
        (scale.is_finite() && scale > 0. && error.is_finite() && error >= 0.).then_some(Self {
            scale: scale.into(),
            error: error.into(),
            values,
        })
    }

    fn upper_bound(&self, other: &Self, sparse: Option<&[(usize, f32)]>) -> f64 {
        if self.values.len() != other.values.len() {
            return f64::INFINITY;
        }
        let product = |a: u8, b: u8| i32::from(a as i8) * i32::from(b as i8);
        let dot: i32 = match sparse {
            Some(terms) => terms
                .iter()
                .map(|(i, _)| product(self.values[*i], other.values[*i]))
                .sum(),
            None => self
                .values
                .iter()
                .zip(other.values)
                .map(|(&a, &b)| product(a, b))
                .sum(),
        };
        // With u=a+du and v=b+dv, the dot error is at most
        // ||du|| ||v|| + ||u|| ||dv|| + ||du|| ||dv||. 2 bounds the
        // norms obtained with f32 summation for d <= MAX_DIM; also allow the
        // original f32 dot/norm operations their dimension-dependent roundoff.
        let margin = 2.0 * (self.error + other.error)
            + self.error * other.error
            + 4.0 * (self.values.len() + 1) as f64 * f64::from(f32::EPSILON);
        f64::from(dot) * self.scale * other.scale + margin
    }
}

pub(super) fn indexed_search(
    db: &Database,
    model: &str,
    query: &CosineQuery<'_>,
    k: usize,
    min_similarity: f32,
    filters_sql: &str,
    values: &[Value],
) -> Result<Option<crate::vector_store::RankedHits>, CoreError> {
    let reader;
    let mut conn = db.conn();
    let large: bool = conn
        .prepare_cached(
            "SELECT NOT EXISTS(SELECT 1 FROM embedding_search_backfill) AND
             EXISTS(SELECT 1 FROM embedding_search_codes WHERE model=?1 LIMIT 1 OFFSET ?2)",
        )?
        .query_row(rusqlite::params![model, MIN_ROWS - 1], |row| row.get(0))?;
    if !large {
        return Ok(None);
    }
    if db.db_path().is_some() && !conn.is_readonly("main")? {
        drop(conn);
        reader = db.read_only_lane()?;
        conn = reader.conn();
    }
    let packed = pack(query.vector, query.norm);
    let Some(code) = Code::unpack(&packed) else {
        return Ok(None);
    };
    let joins = if filters_sql.is_empty() {
        ""
    } else {
        " JOIN chunks c ON c.id=e.chunk_id JOIN documents d ON d.id=c.document_id"
    };
    let sql = format!("SELECT e.chunk_id,e.code FROM embedding_search_codes e{joins} WHERE e.model=?1 {filters_sql}");
    // Source membership, quantized codes and original bytes must come from
    // the same WAL snapshot, even as another connection changes the corpus.
    let tx = conn.unchecked_transaction()?;
    let mut scan = tx.prepare_cached(&sql)?;
    let mut rows = scan.query(rusqlite::params_from_iter(values))?;
    let mut exact = tx.prepare_cached(
        "SELECT chunk_id,vector,CASE WHEN norm_revision=revision THEN vector_norm END
        FROM embeddings WHERE model=?1 AND chunk_id IN (SELECT value FROM json_each(?2))",
    )?;
    let mut heap = BinaryHeap::<VectorHit>::new();
    let mut pending = Vec::with_capacity(BATCH);
    let mut scanned = 0;
    let mut admitted = 0;
    while let Some(row) = rows.next()? {
        scanned += 1;
        let upper = match row.get_ref(1)? {
            rusqlite::types::ValueRef::Blob(bytes) => Code::unpack(bytes)
                .map_or(f64::INFINITY, |other| {
                    code.upper_bound(&other, query.sparse.as_deref())
                }),
            _ => f64::INFINITY,
        };
        let floor = if heap.len() == k {
            heap.peek().unwrap().score
        } else {
            min_similarity
        };
        if upper >= f64::from(floor) {
            admitted += 1;
            pending.push(row.get::<_, String>(0)?);
            if pending.len() == BATCH {
                score_originals(
                    &mut exact,
                    model,
                    query,
                    &pending,
                    min_similarity,
                    k,
                    &mut heap,
                )?;
                pending.clear();
            }
        }
        // An unbuilt index, many equal scores, or a very large k can make
        // gathering original rows by ID costlier than a sequential exact scan.
        if scanned == MIN_ROWS && admitted * 10 >= scanned * 9 {
            return Ok(None);
        }
    }
    if !pending.is_empty() {
        score_originals(
            &mut exact,
            model,
            query,
            &pending,
            min_similarity,
            k,
            &mut heap,
        )?;
    }
    Ok(Some(
        heap.into_sorted_vec()
            .into_iter()
            .map(|hit| (hit.chunk_id, hit.score))
            .collect(),
    ))
}

fn score_originals(
    statement: &mut rusqlite::Statement<'_>,
    model: &str,
    query: &CosineQuery<'_>,
    ids: &[String],
    min: f32,
    k: usize,
    heap: &mut BinaryHeap<VectorHit>,
) -> Result<(), CoreError> {
    let mut rows = statement.query(rusqlite::params![model, serde_json::to_string(ids)?])?;
    while let Some(row) = rows.next()? {
        let bytes = row.get_ref(1)?.as_blob().map_err(rusqlite::Error::from)?;
        if let Some(score) = query.score(bytes, row.get(2)?).filter(|v| *v >= min) {
            let id = row.get_ref(0)?.as_str().map_err(rusqlite::Error::from)?;
            super::record_vector_hit(heap, k, id, score);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn quantized_bounds_cover_exact_dense_sparse_and_nearly_equal_vectors() {
        let mut seed = 0x12f48_u32;
        let mut random = || {
            seed = seed.wrapping_mul(1664525).wrapping_add(1013904223);
            seed as i32 as f32 / i32::MAX as f32
        };
        for dimension in [1, 37, 384, 1024, MAX_DIM] {
            let row: Vec<_> = (0..dimension).map(|_| random()).collect();
            let independent: Vec<_> = (0..dimension).map(|_| random()).collect();
            let queries = [
                independent,
                row.clone(),
                row.iter().map(|v| -1e6 * v).collect(),
                row.iter().map(|v| v * 1e-6 + random() * 1e-12).collect(),
                row.iter()
                    .enumerate()
                    .map(|(i, v)| if i % 10 == 0 { *v } else { 0. })
                    .collect(),
            ];
            let norm = vector_norm(&row);
            let packed_row = pack(&row, norm);
            let row_code = Code::unpack(&packed_row).unwrap();
            let bytes = crate::embed::vector_to_blob(&row);
            for q in queries {
                let query = CosineQuery::new(&q);
                let packed_query = pack(&q, query.norm);
                let upper = Code::unpack(&packed_query)
                    .unwrap()
                    .upper_bound(&row_code, query.sparse.as_deref());
                for stored_norm in [Some(norm), None] {
                    let exact = query.score(&bytes, stored_norm).unwrap();
                    assert!(
                        upper >= f64::from(exact),
                        "d={dimension}: {upper} < {exact}"
                    );
                }
            }
        }
    }
}
