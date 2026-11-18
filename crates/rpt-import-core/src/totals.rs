//! Aggregate registry shared by the seven importers (D014 / WP4,
//! `docs/FORMAT.md` §Totals): aggregates whose whole formula is one catalogued
//! operation over one field lower into `totals[]` entries instead of ledger
//! rows. Compound formulas stay `Open` for WP5 (Rhai).
//!
//! WP18: the registry holds v2 `TotalDef`s — no `nodeIds`. The display node
//! carries `totalId` itself (`rpt_core::v2::Node::total_id`).

use rpt_core::v2::TotalDef;
use rpt_core::{TotalKind, TotalScope};
use std::collections::HashMap;

/// Accumulates `totals[]` while an import runs. One total per source *shape*
/// (`kind` + `fieldPath` + `scope` + `resetOn`): two usages of the same
/// aggregate share the entry. Ids are deterministic: the first display hint
/// wins, later ones get `-2`, `-3`, … suffixes.
#[derive(Debug, Default, Clone)]
pub(crate) struct TotalRegistry {
    defs: Vec<TotalDef>,
    by_shape: HashMap<String, usize>,
    used_ids: HashMap<String, usize>,
}

impl TotalRegistry {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    /// Registers (or reuses) the total with the given shape; returns its id.
    /// `name_hint` seeds the deterministic id (object/variable/total name).
    pub(crate) fn ensure(
        &mut self,
        shape: &str,
        name_hint: Option<&str>,
        kind: TotalKind,
        field_path: &str,
        scope: TotalScope,
        reset_on: Option<&str>,
    ) -> String {
        if let Some(&index) = self.by_shape.get(shape) {
            return self.defs[index].id.clone();
        }
        let id = self.alloc_id(name_hint, &kind, field_path);
        self.defs.push(TotalDef {
            id: id.clone(),
            kind,
            field_path: field_path.to_string(),
            scope,
            reset_on: reset_on.map(str::to_string),
        });
        self.by_shape.insert(shape.to_string(), self.defs.len() - 1);
        id
    }

    /// The row field a total accumulates (WP6 Formato: a display node formats
    /// the total value with the field's format).
    pub(crate) fn field_path_of(&self, total_id: &str) -> Option<&str> {
        self.defs
            .iter()
            .find(|t| t.id == total_id)
            .map(|t| t.field_path.as_str())
    }

    /// Adopts a finished definition (subreport inlining): a same-shape entry
    /// already in the registry wins and its id is returned — the caller
    /// rewrites the nested display nodes' `totalId` to it. Otherwise the def
    /// joins verbatim under its (already prefixed) id.
    pub(crate) fn adopt(&mut self, def: TotalDef) -> String {
        let shape = format!(
            "{}|{}|{}|{}",
            def.kind.as_str(),
            def.field_path,
            def.scope.as_str(),
            def.reset_on.clone().unwrap_or_default()
        );
        if let Some(&index) = self.by_shape.get(&shape) {
            return self.defs[index].id.clone();
        }
        let id = def.id.clone();
        self.by_shape.insert(shape, self.defs.len());
        self.defs.push(def);
        id
    }

    /// Deterministic id: the sanitized hint, or `total-{kind}[-{leaf}]` when the
    /// source carries no usable name.
    fn alloc_id(&mut self, hint: Option<&str>, kind: &TotalKind, field_path: &str) -> String {
        let base = hint
            .map(sanitize_total_id)
            .filter(|s| s != "total")
            .unwrap_or_else(|| {
                let leaf = field_path
                    .split('.')
                    .next_back()
                    .unwrap_or(field_path)
                    .trim();
                if leaf.is_empty() {
                    sanitize_total_id(&format!("total-{}", kind.as_str()))
                } else {
                    sanitize_total_id(&format!("total-{}-{}", kind.as_str(), leaf))
                }
            });
        let counter = self.used_ids.entry(base.clone()).or_insert(0);
        *counter += 1;
        if *counter == 1 {
            base
        } else {
            format!("{base}-{}", *counter)
        }
    }

    pub(crate) fn finish(self) -> Vec<TotalDef> {
        self.defs
    }
}

/// Node-id grammar for total ids (`^[A-Za-z0-9_-]+$`); unsafe chars collapse to
/// `_`, empty falls back to `total`.
pub(crate) fn sanitize_total_id(raw: &str) -> String {
    let out: String = raw
        .trim()
        .chars()
        .map(|c| {
            if c.is_ascii_alphanumeric() || c == '_' || c == '-' {
                c
            } else {
                '_'
            }
        })
        .collect();
    let trimmed = out.trim_matches('_').to_string();
    if trimmed.is_empty() {
        "total".to_string()
    } else {
        trimmed
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_shape_shares_one_total() {
        let mut reg = TotalRegistry::new();
        let first = reg.ensure(
            "sum|item.qty|report|",
            Some("ValTotal"),
            TotalKind::Sum,
            "item.qty",
            TotalScope::Report,
            None,
        );
        let second = reg.ensure(
            "sum|item.qty|report|",
            Some("OtherName"),
            TotalKind::Sum,
            "item.qty",
            TotalScope::Report,
            None,
        );
        assert_eq!(first, second);
        let defs = reg.finish();
        assert_eq!(defs.len(), 1);
        assert_eq!(defs[0].id, "ValTotal");
    }

    #[test]
    fn different_shapes_get_distinct_deterministic_ids() {
        let mut reg = TotalRegistry::new();
        let a = reg.ensure(
            "sum|item.qty|report|",
            Some("Val Total"),
            TotalKind::Sum,
            "item.qty",
            TotalScope::Report,
            None,
        );
        let b = reg.ensure(
            "sum|item.qty|page|",
            Some("Val Total"),
            TotalKind::Sum,
            "item.qty",
            TotalScope::Page,
            None,
        );
        let c = reg.ensure(
            "count||report|",
            None,
            TotalKind::Count,
            "",
            TotalScope::Report,
            None,
        );
        assert_eq!(a, "Val_Total");
        assert_eq!(b, "Val_Total-2");
        assert_eq!(c, "total-count");
    }
}
