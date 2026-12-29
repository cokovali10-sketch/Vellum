//! Typed local-first database engine (Notion-style tables, relations, views, and query AST).

use std::collections::BTreeMap;
use vellum_core::{json_escape, now_ms, VellumError, VellumId, VellumResult};

/// Schema type of a database column/property.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum PropType {
    Text,
    Number,
    Checkbox,
    Select(Vec<String>),
    MultiSelect(Vec<String>),
    Date,
    Relation { target_table: String },
}

/// Typed runtime cell value.
#[derive(Debug, Clone, PartialEq)]
pub enum PropValue {
    Null,
    Text(String),
    Number(f64),
    Checkbox(bool),
    Select(String),
    MultiSelect(Vec<String>),
    Date(String),
    Relation(Vec<VellumId>),
}

impl PropValue {
    pub fn is_empty(&self) -> bool {
        match self {
            PropValue::Null => true,
            PropValue::Text(s) | PropValue::Select(s) | PropValue::Date(s) => s.trim().is_empty(),
            PropValue::MultiSelect(v) => v.is_empty(),
            PropValue::Relation(v) => v.is_empty(),
            PropValue::Number(_) | PropValue::Checkbox(_) => false,
        }
    }

    pub fn to_json(&self) -> String {
        match self {
            PropValue::Null => "null".to_string(),
            PropValue::Text(s) | PropValue::Select(s) | PropValue::Date(s) => {
                format!("\"{}\"", json_escape(s))
            }
            PropValue::Number(n) => {
                if n.is_finite() {
                    format!("{}", n)
                } else {
                    "null".to_string()
                }
            }
            PropValue::Checkbox(b) => if *b { "true" } else { "false" }.to_string(),
            PropValue::MultiSelect(items) => {
                let inner: Vec<String> = items
                    .iter()
                    .map(|s| format!("\"{}\"", json_escape(s)))
                    .collect();
                format!("[{}]", inner.join(","))
            }
            PropValue::Relation(ids) => {
                let inner: Vec<String> = ids
                    .iter()
                    .map(|id| format!("\"{}\"", json_escape(id.as_str())))
                    .collect();
                format!("[{}]", inner.join(","))
            }
        }
    }

    /// Sort key comparison helper handling numbers numerically and text lexicographically.
    pub fn cmp_loose(&self, other: &Self) -> std::cmp::Ordering {
        match (self, other) {
            (PropValue::Number(a), PropValue::Number(b)) => {
                a.partial_cmp(b).unwrap_or(std::cmp::Ordering::Equal)
            }
            (PropValue::Checkbox(a), PropValue::Checkbox(b)) => a.cmp(b),
            (PropValue::Text(a), PropValue::Text(b))
            | (PropValue::Select(a), PropValue::Select(b))
            | (PropValue::Date(a), PropValue::Date(b)) => a.cmp(b),
            (PropValue::Null, PropValue::Null) => std::cmp::Ordering::Equal,
            (PropValue::Null, _) => std::cmp::Ordering::Greater,
            (_, PropValue::Null) => std::cmp::Ordering::Less,
            _ => std::cmp::Ordering::Equal,
        }
    }
}

/// Column definition inside a [`Database`].
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ColumnDef {
    pub name: String,
    pub prop_type: PropType,
}

/// A single row record inside a [`Database`].
#[derive(Debug, Clone, PartialEq)]
pub struct Row {
    pub id: VellumId,
    pub values: BTreeMap<String, PropValue>,
    pub updated_at_ms: u64,
}

/// Composable query filter AST.
#[derive(Debug, Clone, PartialEq)]
pub enum FilterExpr {
    Eq { column: String, value: PropValue },
    Contains { column: String, needle: String },
    Gt { column: String, threshold: f64 },
    Lt { column: String, threshold: f64 },
    IsEmpty { column: String },
    And(Vec<FilterExpr>),
    Or(Vec<FilterExpr>),
    Not(Box<FilterExpr>),
}

impl FilterExpr {
    pub fn matches(&self, row: &Row) -> bool {
        match self {
            FilterExpr::Eq { column, value } => {
                row.values.get(column).unwrap_or(&PropValue::Null) == value
            }
            FilterExpr::Contains { column, needle } => {
                let n = needle.to_ascii_lowercase();
                match row.values.get(column) {
                    Some(PropValue::Text(s)) | Some(PropValue::Select(s)) => {
                        s.to_ascii_lowercase().contains(&n)
                    }
                    Some(PropValue::MultiSelect(items)) => {
                        items.iter().any(|i| i.to_ascii_lowercase().contains(&n))
                    }
                    _ => false,
                }
            }
            FilterExpr::Gt { column, threshold } => match row.values.get(column) {
                Some(PropValue::Number(v)) => v > threshold,
                _ => false,
            },
            FilterExpr::Lt { column, threshold } => match row.values.get(column) {
                Some(PropValue::Number(v)) => v < threshold,
                _ => false,
            },
            FilterExpr::IsEmpty { column } => {
                row.values.get(column).is_none_or(PropValue::is_empty)
            }
            FilterExpr::And(exprs) => exprs.iter().all(|e| e.matches(row)),
            FilterExpr::Or(exprs) => exprs.iter().any(|e| e.matches(row)),
            FilterExpr::Not(inner) => !inner.matches(row),
        }
    }
}

/// Sort directive for table/board queries.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SortSpec {
    pub column: String,
    pub descending: bool,
}

/// Saved visual projection over a database.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum ViewKind {
    Table,
    Board { group_by: String },
    Calendar { date_column: String },
    Gallery,
}

/// Typed Notion-style database table.
#[derive(Debug, Clone)]
pub struct Database {
    pub id: VellumId,
    pub name: String,
    pub columns: BTreeMap<String, ColumnDef>,
    pub rows: BTreeMap<String, Row>,
    pub views: BTreeMap<String, ViewKind>,
}

impl Database {
    pub fn new(name: impl Into<String>) -> Self {
        let name = name.into();
        let id = VellumId::from_seed("db", &name);
        Self {
            id,
            name,
            columns: BTreeMap::new(),
            rows: BTreeMap::new(),
            views: BTreeMap::new(),
        }
    }

    pub fn add_column(&mut self, name: impl Into<String>, prop_type: PropType) {
        let name = name.into();
        self.columns
            .insert(name.clone(), ColumnDef { name, prop_type });
    }

    /// Validate a row's values against the table schema.
    pub fn validate_values(&self, values: &BTreeMap<String, PropValue>) -> VellumResult<()> {
        for (col, val) in values {
            let Some(def) = self.columns.get(col) else {
                return Err(VellumError::InvalidInput(format!(
                    "unknown column '{}' in database '{}'",
                    col, self.name
                )));
            };
            if matches!(val, PropValue::Null) {
                continue;
            }
            let ok = match (&def.prop_type, val) {
                (PropType::Text, PropValue::Text(_)) => true,
                (PropType::Number, PropValue::Number(n)) => n.is_finite(),
                (PropType::Checkbox, PropValue::Checkbox(_)) => true,
                (PropType::Date, PropValue::Date(_)) => true,
                (PropType::Select(opts), PropValue::Select(s)) => opts.contains(s),
                (PropType::MultiSelect(opts), PropValue::MultiSelect(items)) => {
                    items.iter().all(|i| opts.contains(i))
                }
                (PropType::Relation { .. }, PropValue::Relation(_)) => true,
                _ => false,
            };
            if !ok {
                return Err(VellumError::InvalidInput(format!(
                    "type or option mismatch for column '{}'",
                    col
                )));
            }
        }
        Ok(())
    }

    /// Insert a validated row and return its generated [`VellumId`].
    pub fn insert_row(&mut self, values: BTreeMap<String, PropValue>) -> VellumResult<VellumId> {
        self.validate_values(&values)?;
        let seq = self.rows.len() + 1;
        let id = VellumId::from_seed("row", &format!("{}|{}|{}", self.name, seq, now_ms()));
        let row = Row {
            id: id.clone(),
            values,
            updated_at_ms: now_ms(),
        };
        self.rows.insert(id.0.clone(), row);
        Ok(id)
    }

    /// Query rows with optional [`FilterExpr`] and [`SortSpec`].
    pub fn query(&self, filter: Option<&FilterExpr>, sort: Option<&SortSpec>) -> Vec<&Row> {
        let mut out: Vec<&Row> = self
            .rows
            .values()
            .filter(|r| filter.is_none_or(|f| f.matches(r)))
            .collect();
        if let Some(s) = sort {
            out.sort_by(|a, b| {
                let va = a.values.get(&s.column).unwrap_or(&PropValue::Null);
                let vb = b.values.get(&s.column).unwrap_or(&PropValue::Null);
                let ord = va.cmp_loose(vb);
                if s.descending {
                    ord.reverse()
                } else {
                    ord
                }
            });
        }
        out
    }

    /// Group rows by a `Select` / `Text` column (for Kanban Board views).
    pub fn group_by(&self, column: &str) -> BTreeMap<String, Vec<&Row>> {
        let mut groups: BTreeMap<String, Vec<&Row>> = BTreeMap::new();
        for row in self.rows.values() {
            let key = match row.values.get(column) {
                Some(PropValue::Select(s)) | Some(PropValue::Text(s)) => s.clone(),
                _ => "Ungrouped".to_string(),
            };
            groups.entry(key).or_default().push(row);
        }
        groups
    }

    /// Export database schema and rows to compact JSON.
    pub fn to_json(&self) -> String {
        let rows_json: Vec<String> = self
            .rows
            .values()
            .map(|r| {
                let cells: Vec<String> = r
                    .values
                    .iter()
                    .map(|(k, v)| format!("\"{}\":{}", json_escape(k), v.to_json()))
                    .collect();
                format!(
                    "{{\"id\":\"{}\",\"values\":{{{}}}}}",
                    json_escape(r.id.as_str()),
                    cells.join(",")
                )
            })
            .collect();
        format!(
            "{{\"id\":\"{}\",\"name\":\"{}\",\"row_count\":{},\"rows\":[{}]}}",
            json_escape(self.id.as_str()),
            json_escape(&self.name),
            self.rows.len(),
            rows_json.join(",")
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_filters_sorts_and_groups_typed_database_rows() {
        let mut db = Database::new("Projects");
        db.add_column("Title", PropType::Text);
        db.add_column("Score", PropType::Number);
        db.add_column(
            "Status",
            PropType::Select(vec!["Todo".into(), "Doing".into(), "Done".into()]),
        );

        let mut r1 = BTreeMap::new();
        r1.insert("Title".into(), PropValue::Text("Alpha".into()));
        r1.insert("Score".into(), PropValue::Number(90.0));
        r1.insert("Status".into(), PropValue::Select("Doing".into()));
        db.insert_row(r1).unwrap();

        let mut r2 = BTreeMap::new();
        r2.insert("Title".into(), PropValue::Text("Beta".into()));
        r2.insert("Score".into(), PropValue::Number(45.0));
        r2.insert("Status".into(), PropValue::Select("Todo".into()));
        db.insert_row(r2).unwrap();

        // Reject invalid select option
        let mut bad = BTreeMap::new();
        bad.insert("Status".into(), PropValue::Select("Unknown".into()));
        assert!(db.insert_row(bad).is_err());

        // Compound filter + descending numeric sort
        let f = FilterExpr::And(vec![
            FilterExpr::Gt {
                column: "Score".into(),
                threshold: 40.0,
            },
            FilterExpr::Not(Box::new(FilterExpr::Eq {
                column: "Status".into(),
                value: PropValue::Select("Done".into()),
            })),
        ]);
        let sort = SortSpec {
            column: "Score".into(),
            descending: true,
        };
        let res = db.query(Some(&f), Some(&sort));
        assert_eq!(res.len(), 2);
        assert_eq!(
            res[0].values.get("Title"),
            Some(&PropValue::Text("Alpha".into()))
        );

        let board = db.group_by("Status");
        assert_eq!(board.get("Doing").map(Vec::len), Some(1));
        assert_eq!(board.get("Todo").map(Vec::len), Some(1));
        assert!(db.to_json().contains("\"name\":\"Projects\""));
    }
}
