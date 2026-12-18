//! Failure clustering, scorecard aggregation, and Markdown/JSON report rendering.

use std::collections::BTreeMap;
use std::path::Path;

use crate::{FileResult, RankedCluster, Scorecard};

fn normalize_entity_refs(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let bytes = text.as_bytes();
    let mut i = 0usize;
    while i < bytes.len() {
        if bytes[i] == b'#' && i + 1 < bytes.len() && bytes[i + 1].is_ascii_digit() {
            out.push_str("#N");
            i += 1;
            while i < bytes.len() && bytes[i].is_ascii_digit() {
                i += 1;
            }
            continue;
        }
        let rest = &text[i..];
        let mut matched_prefix = None;
        for prefix in ["Face(", "Edge(", "Vertex(", "Shell(", "Loop("] {
            if let Some(after) = rest.strip_prefix(prefix)
                && let Some(close) = after.find(')')
                && !after[..close].is_empty()
                && after[..close].bytes().all(|b| b.is_ascii_digit())
            {
                matched_prefix = Some((prefix, prefix.len() + close + 1));
                break;
            }
        }
        if let Some((prefix, skip_len)) = matched_prefix {
            out.push_str(prefix);
            out.push_str("N)");
            i += skip_len;
            continue;
        }
        let ch = rest.chars().next().unwrap_or(' ');
        out.push(ch);
        i += ch.len_utf8();
    }
    out
}

pub(crate) fn classify_cluster(stage: &str, msg: &str) -> String {
    let first_line = msg.lines().next().unwrap_or(msg).trim();
    let normalized = normalize_entity_refs(first_line);
    let cleaned = if let Some((head, tail)) = normalized.split_once(':') {
        let head = head.trim();
        let tail = tail.trim();
        if head.len() <= 32 && !tail.is_empty() {
            let sub: String = tail.chars().take(96).collect();
            format!("{head}: {sub}")
        } else {
            head.chars().take(96).collect()
        }
    } else {
        normalized.chars().take(96).collect()
    };
    format!("{stage}: {cleaned}")
}

fn percentile(sorted: &[f64], p: f64) -> f64 {
    if sorted.is_empty() {
        return 0.0;
    }
    let idx = ((sorted.len() - 1) as f64 * p).round() as usize;
    sorted[idx.min(sorted.len() - 1)]
}

pub(crate) fn build_scorecard(
    discovered_files: usize,
    dedup_skipped: usize,
    synthetic_generated: usize,
    files: Vec<FileResult>,
) -> Scorecard {
    let total_files = files.len();
    let skipped_size_limit = files
        .iter()
        .filter(|f| f.status == "skipped_size_limit")
        .count();
    let evaluated_files = total_files.saturating_sub(skipped_size_limit);
    let import_ok = files.iter().filter(|f| f.import_ok).count();
    let validate_ok = files.iter().filter(|f| f.validate_ok).count();
    let watertight = files.iter().filter(|f| f.watertight).count();
    let secondary_edit_ok = files.iter().filter(|f| f.secondary_edit_ok).count();
    let offset_faces_ok = files.iter().filter(|f| f.offset_faces_ok).count();
    let shell_ok = files.iter().filter(|f| f.shell_ok).count();
    let roundtrip_ok = files.iter().filter(|f| f.roundtrip_ok).count();

    let mut durations: Vec<f64> = files
        .iter()
        .filter(|f| f.status != "skipped_size_limit")
        .map(|f| f.duration_ms)
        .collect();
    durations.sort_by(|a, b| a.total_cmp(b));
    let p50_ms = percentile(&durations, 0.50);
    let p95_ms = percentile(&durations, 0.95);
    let max_ms = durations.last().copied().unwrap_or(0.0);

    let mut failure_clusters: BTreeMap<String, usize> = BTreeMap::new();
    let mut cluster_samples: BTreeMap<String, Vec<String>> = BTreeMap::new();
    for f in &files {
        if f.status == "skipped_size_limit" {
            continue;
        }
        let sample_name = Path::new(&f.path)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(&f.path)
            .to_string();
        for cluster in &f.failure_clusters {
            *failure_clusters.entry(cluster.clone()).or_insert(0) += 1;
            let samples = cluster_samples.entry(cluster.clone()).or_default();
            if samples.len() < 5 && !samples.contains(&sample_name) {
                samples.push(sample_name.clone());
            }
        }
    }

    let mut top_failure_clusters: Vec<RankedCluster> = failure_clusters
        .iter()
        .map(|(cluster, count)| RankedCluster {
            cluster: cluster.clone(),
            count: *count,
            sample_files: cluster_samples.get(cluster).cloned().unwrap_or_default(),
        })
        .collect();
    top_failure_clusters.sort_by(|a, b| {
        b.count
            .cmp(&a.count)
            .then_with(|| a.cluster.cmp(&b.cluster))
    });

    Scorecard {
        discovered_files,
        dedup_skipped,
        synthetic_generated,
        total_files,
        evaluated_files,
        skipped_size_limit,
        import_ok,
        validate_ok,
        watertight,
        secondary_edit_ok,
        offset_faces_ok,
        shell_ok,
        roundtrip_ok,
        p50_ms,
        p95_ms,
        max_ms,
        failure_clusters,
        top_failure_clusters,
        files,
    }
}

fn pct(count: usize, total: usize) -> f64 {
    if total == 0 {
        0.0
    } else {
        (count as f64 / total as f64) * 100.0
    }
}

fn ok_fail_label(flag: bool, skipped: bool) -> &'static str {
    if skipped {
        "skip"
    } else if flag {
        "ok"
    } else {
        "fail"
    }
}

pub(crate) fn render_markdown(card: &Scorecard) {
    let denom = card.evaluated_files;
    println!("# STEP Corpus Benchmark Scorecard\n");
    println!("| Metric | Value |");
    println!("| --- | --- |");
    println!("| Discovered files | {} |", card.discovered_files);
    println!("| Dedup skipped | {} |", card.dedup_skipped);
    println!("| Synthetic generated | {} |", card.synthetic_generated);
    println!("| Total files | {} |", card.total_files);
    println!("| Skipped (size limit) | {} |", card.skipped_size_limit);
    println!("| Evaluated files | {} |", card.evaluated_files);
    println!(
        "| Import OK | {} ({:.1}%) |",
        card.import_ok,
        pct(card.import_ok, denom)
    );
    println!(
        "| Validate OK | {} ({:.1}%) |",
        card.validate_ok,
        pct(card.validate_ok, denom)
    );
    println!(
        "| Watertight | {} ({:.1}%) |",
        card.watertight,
        pct(card.watertight, denom)
    );
    println!(
        "| Secondary edit OK | {} ({:.1}%) |",
        card.secondary_edit_ok,
        pct(card.secondary_edit_ok, denom)
    );
    println!(
        "| Offset faces OK | {} ({:.1}%) |",
        card.offset_faces_ok,
        pct(card.offset_faces_ok, denom)
    );
    println!(
        "| Shell OK | {} ({:.1}%) |",
        card.shell_ok,
        pct(card.shell_ok, denom)
    );
    println!(
        "| Roundtrip OK | {} ({:.1}%) |",
        card.roundtrip_ok,
        pct(card.roundtrip_ok, denom)
    );
    println!("| Duration P50 (ms) | {:.2} |", card.p50_ms);
    println!("| Duration P95 (ms) | {:.2} |", card.p95_ms);
    println!("| Duration Max (ms) | {:.2} |", card.max_ms);

    println!("\n## Top Failure Clusters\n");
    if card.top_failure_clusters.is_empty() {
        println!("None.\n");
    } else {
        println!("| Rank | Cluster | Count | Sample Files |");
        println!("| --- | --- | --- | --- |");
        for (idx, item) in card.top_failure_clusters.iter().enumerate() {
            let samples = item
                .sample_files
                .iter()
                .map(|s| format!("`{s}`"))
                .collect::<Vec<_>>()
                .join(", ");
            println!(
                "| {} | `{}` | {} | {} |",
                idx + 1,
                item.cluster.replace('|', "\\|"),
                item.count,
                samples
            );
        }
        println!();
    }

    println!("## Per-File Diagnostics\n");
    println!(
        "| File | Status | Size (MiB) | Import | Bodies | Kinds | Open Edges | Validate | Watertight | Edit | Offset | Shell | Roundtrip | Duration (ms) | Diagnostic |"
    );
    println!(
        "| --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- | --- |"
    );
    for f in &card.files {
        let skipped = f.status == "skipped_size_limit";
        let name = Path::new(&f.path)
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or(&f.path);
        let size_mib = (f.file_bytes as f64) / (1024.0 * 1024.0);
        let kinds = if f.body_kinds.is_empty() {
            "-".to_string()
        } else {
            f.body_kinds.join(",")
        };
        let edit_label = if skipped {
            "skip".to_string()
        } else {
            match (f.secondary_edit_ok, &f.secondary_edit_kind) {
                (true, Some(kind)) => format!("ok ({kind})"),
                (true, None) => "ok".to_string(),
                (false, _) => "fail".to_string(),
            }
        };
        let rt_label = if skipped {
            "skip".to_string()
        } else if f.roundtrip_ok {
            match f.roundtrip_rel_vol_delta {
                Some(d) => format!("ok ({d:.1e})"),
                None => "ok".to_string(),
            }
        } else {
            "fail".to_string()
        };
        let diag = f
            .diagnostic
            .as_deref()
            .unwrap_or("-")
            .replace('|', "\\|")
            .replace('\n', " ");
        println!(
            "| `{name}` | {} | {:.2} | {} | {} | {kinds} | {} | {} | {} | {edit_label} | {} | {} | {rt_label} | {:.2} | {diag} |",
            f.status,
            size_mib,
            ok_fail_label(f.import_ok, skipped),
            f.body_count,
            f.open_edges,
            ok_fail_label(f.validate_ok, skipped),
            ok_fail_label(f.watertight, skipped),
            ok_fail_label(f.offset_faces_ok, skipped),
            ok_fail_label(f.shell_ok, skipped),
            f.duration_ms,
        );
    }
}

fn json_escape(s: &str) -> String {
    let mut out = String::with_capacity(s.len() + 2);
    out.push('"');
    for ch in s.chars() {
        match ch {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            '\n' => out.push_str("\\n"),
            '\r' => out.push_str("\\r"),
            '\t' => out.push_str("\\t"),
            c if (c as u32) < 0x20 => {
                out.push_str(&format!("\\u{:04x}", c as u32));
            }
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn json_opt_str(v: Option<&str>) -> String {
    match v {
        Some(s) => json_escape(s),
        None => "null".to_string(),
    }
}

fn json_opt_f64(v: Option<f64>) -> String {
    match v {
        Some(x) if x.is_finite() => format!("{x:.6e}"),
        _ => "null".to_string(),
    }
}

pub(crate) fn render_json(card: &Scorecard) {
    let denom = card.evaluated_files;
    println!("{{");
    println!("  \"discovered_files\": {},", card.discovered_files);
    println!("  \"dedup_skipped\": {},", card.dedup_skipped);
    println!("  \"synthetic_generated\": {},", card.synthetic_generated);
    println!("  \"total_files\": {},", card.total_files);
    println!("  \"evaluated_files\": {},", card.evaluated_files);
    println!("  \"skipped_size_limit\": {},", card.skipped_size_limit);
    println!("  \"import_ok\": {},", card.import_ok);
    println!("  \"import_ok_pct\": {:.2},", pct(card.import_ok, denom));
    println!("  \"validate_ok\": {},", card.validate_ok);
    println!(
        "  \"validate_ok_pct\": {:.2},",
        pct(card.validate_ok, denom)
    );
    println!("  \"watertight\": {},", card.watertight);
    println!("  \"watertight_pct\": {:.2},", pct(card.watertight, denom));
    println!("  \"secondary_edit_ok\": {},", card.secondary_edit_ok);
    println!(
        "  \"secondary_edit_ok_pct\": {:.2},",
        pct(card.secondary_edit_ok, denom)
    );
    println!("  \"offset_faces_ok\": {},", card.offset_faces_ok);
    println!(
        "  \"offset_faces_ok_pct\": {:.2},",
        pct(card.offset_faces_ok, denom)
    );
    println!("  \"shell_ok\": {},", card.shell_ok);
    println!("  \"shell_ok_pct\": {:.2},", pct(card.shell_ok, denom));
    println!("  \"roundtrip_ok\": {},", card.roundtrip_ok);
    println!(
        "  \"roundtrip_ok_pct\": {:.2},",
        pct(card.roundtrip_ok, denom)
    );
    println!("  \"p50_ms\": {:.3},", card.p50_ms);
    println!("  \"p95_ms\": {:.3},", card.p95_ms);
    println!("  \"max_ms\": {:.3},", card.max_ms);

    println!("  \"failure_clusters\": {{");
    let cluster_len = card.failure_clusters.len();
    for (idx, (cluster, count)) in card.failure_clusters.iter().enumerate() {
        let comma = if idx + 1 < cluster_len { "," } else { "" };
        println!("    {}: {count}{comma}", json_escape(cluster));
    }
    println!("  }},");

    println!("  \"top_failure_clusters\": [");
    let ranked_len = card.top_failure_clusters.len();
    for (idx, item) in card.top_failure_clusters.iter().enumerate() {
        let comma = if idx + 1 < ranked_len { "," } else { "" };
        let samples_json: Vec<String> = item.sample_files.iter().map(|s| json_escape(s)).collect();
        println!("    {{");
        println!("      \"rank\": {},", idx + 1);
        println!("      \"cluster\": {},", json_escape(&item.cluster));
        println!("      \"count\": {},", item.count);
        println!("      \"sample_files\": [{}]", samples_json.join(", "));
        println!("    }}{comma}");
    }
    println!("  ],");

    println!("  \"files\": [");
    let files_len = card.files.len();
    for (idx, f) in card.files.iter().enumerate() {
        let comma = if idx + 1 < files_len { "," } else { "" };
        let kinds_json: Vec<String> = f.body_kinds.iter().map(|k| json_escape(k)).collect();
        let clusters_json: Vec<String> =
            f.failure_clusters.iter().map(|c| json_escape(c)).collect();
        println!("    {{");
        println!("      \"path\": {},", json_escape(&f.path));
        println!("      \"status\": {},", json_escape(&f.status));
        println!("      \"file_bytes\": {},", f.file_bytes);
        println!("      \"duration_ms\": {:.3},", f.duration_ms);
        println!("      \"import_ok\": {},", f.import_ok);
        println!("      \"is_assembly\": {},", f.is_assembly);
        println!("      \"body_count\": {},", f.body_count);
        println!("      \"body_kinds\": [{}],", kinds_json.join(", "));
        println!("      \"open_edges\": {},", f.open_edges);
        println!("      \"validate_ok\": {},", f.validate_ok);
        println!("      \"tessellate_ok\": {},", f.tessellate_ok);
        println!("      \"triangle_count\": {},", f.triangle_count);
        println!("      \"watertight\": {},", f.watertight);
        println!("      \"secondary_edit_ok\": {},", f.secondary_edit_ok);
        println!(
            "      \"secondary_edit_kind\": {},",
            json_opt_str(f.secondary_edit_kind.as_deref())
        );
        println!("      \"offset_faces_ok\": {},", f.offset_faces_ok);
        println!("      \"shell_ok\": {},", f.shell_ok);
        println!("      \"roundtrip_ok\": {},", f.roundtrip_ok);
        println!(
            "      \"roundtrip_rel_vol_delta\": {},",
            json_opt_f64(f.roundtrip_rel_vol_delta)
        );
        println!(
            "      \"failure_cluster\": {},",
            json_opt_str(f.failure_cluster.as_deref())
        );
        println!(
            "      \"failure_clusters\": [{}],",
            clusters_json.join(", ")
        );
        println!(
            "      \"diagnostic\": {}",
            json_opt_str(f.diagnostic.as_deref())
        );
        println!("    }}{comma}");
    }
    println!("  ]");
    println!("}}");
}
