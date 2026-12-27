//! Pure view-model builders for Pill Task Manager (grouping, sorting, filtering).
//! Kept free of Win32/Direct2D types so all logic is fast and unit-tested.

use crate::system::taskmgr_engine::ProcessEntry;
use crate::system::taskmgr_extras::PortEntry;
use std::collections::{HashMap, HashSet};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SortCol {
    Name,
    Pid,
    Cpu,
    Ram,
}

#[derive(Clone, Debug)]
pub enum ProcessRow {
    Group {
        key: String,
        name: String,
        exe_path: String,
        primary_pid: u32,
        member_pids: Vec<u32>,
        total_cpu: f32,
        total_ram: u64,
        expanded: bool,
        has_eco: bool,
        has_suspended: bool,
    },
    Single {
        proc_idx: usize,
        is_child: bool,
    },
}

/// Builds the virtualized row list for the Processes tab (either grouped by executable
/// with expandable children or flat). Runs in O(N log N) over the snapshot.
#[allow(clippy::too_many_arguments)]
pub fn build_process_rows(
    procs: &[ProcessEntry],
    query: &str,
    sort_col: SortCol,
    sort_desc: bool,
    grouped: bool,
    expanded_groups: &HashSet<String>,
    eco_pids: &HashSet<u32>,
    suspended_pids: &HashSet<u32>,
) -> Vec<ProcessRow> {
    let q = query.trim().to_lowercase();
    let matches_query = |p: &ProcessEntry| -> bool {
        q.is_empty() || p.name_lower.contains(&q) || p.pid.to_string().contains(&q)
    };

    if !grouped {
        let mut indices: Vec<usize> = procs
            .iter()
            .enumerate()
            .filter_map(|(i, p)| if matches_query(p) { Some(i) } else { None })
            .collect();
        sort_indices(&mut indices, procs, sort_col, sort_desc);
        return indices
            .into_iter()
            .map(|proc_idx| ProcessRow::Single {
                proc_idx,
                is_child: false,
            })
            .collect();
    }

    // Group matching processes by lowercase image name
    let mut by_key: HashMap<&str, Vec<usize>> = HashMap::with_capacity(procs.len() / 2 + 1);
    for (i, p) in procs.iter().enumerate() {
        if matches_query(p) {
            by_key.entry(p.name_lower.as_str()).or_default().push(i);
        }
    }

    struct GroupBucket {
        key: String,
        name: String,
        exe_path: String,
        primary_pid: u32,
        total_cpu: f32,
        total_ram: u64,
        indices: Vec<usize>,
    }

    let mut buckets: Vec<GroupBucket> = Vec::with_capacity(by_key.len());
    for (key, mut indices) in by_key {
        sort_indices(&mut indices, procs, sort_col, sort_desc);
        let first = &procs[indices[0]];
        let mut total_cpu = 0.0_f32;
        let mut total_ram = 0u64;
        let mut exe_path = String::new();
        for &idx in &indices {
            let p = &procs[idx];
            total_cpu += p.cpu_pct;
            total_ram = total_ram.saturating_add(p.ram_bytes);
            if exe_path.is_empty() && !p.exe_path.is_empty() {
                exe_path = p.exe_path.clone();
            }
        }
        buckets.push(GroupBucket {
            key: key.to_string(),
            name: first.name.clone(),
            exe_path,
            primary_pid: first.pid,
            total_cpu: total_cpu.min(100.0),
            total_ram,
            indices,
        });
    }

    buckets.sort_by(|a, b| {
        let ord = match sort_col {
            SortCol::Name => a.key.cmp(&b.key),
            SortCol::Pid => a.primary_pid.cmp(&b.primary_pid),
            SortCol::Cpu => a
                .total_cpu
                .total_cmp(&b.total_cpu)
                .then_with(|| a.total_ram.cmp(&b.total_ram)),
            SortCol::Ram => a
                .total_ram
                .cmp(&b.total_ram)
                .then_with(|| a.total_cpu.total_cmp(&b.total_cpu)),
        };
        if sort_desc { ord.reverse() } else { ord }.then_with(|| a.primary_pid.cmp(&b.primary_pid))
    });

    let mut rows = Vec::with_capacity(buckets.len() + 16);
    for b in buckets {
        if b.indices.len() == 1 {
            rows.push(ProcessRow::Single {
                proc_idx: b.indices[0],
                is_child: false,
            });
        } else {
            let expanded = expanded_groups.contains(&b.key);
            let member_pids: Vec<u32> = b.indices.iter().map(|&i| procs[i].pid).collect();
            let has_eco = member_pids.iter().any(|pid| eco_pids.contains(pid));
            let has_suspended = member_pids.iter().any(|pid| suspended_pids.contains(pid));
            rows.push(ProcessRow::Group {
                key: b.key,
                name: b.name,
                exe_path: b.exe_path,
                primary_pid: b.primary_pid,
                member_pids,
                total_cpu: b.total_cpu,
                total_ram: b.total_ram,
                expanded,
                has_eco,
                has_suspended,
            });
            if expanded {
                for proc_idx in b.indices {
                    rows.push(ProcessRow::Single {
                        proc_idx,
                        is_child: true,
                    });
                }
            }
        }
    }

    rows
}

fn sort_indices(indices: &mut [usize], procs: &[ProcessEntry], col: SortCol, desc: bool) {
    indices.sort_by(|&a, &b| {
        let pa = &procs[a];
        let pb = &procs[b];
        let ord = match col {
            SortCol::Name => pa.name_lower.cmp(&pb.name_lower),
            SortCol::Pid => pa.pid.cmp(&pb.pid),
            SortCol::Cpu => pa
                .cpu_pct
                .total_cmp(&pb.cpu_pct)
                .then_with(|| pa.ram_bytes.cmp(&pb.ram_bytes)),
            SortCol::Ram => pa
                .ram_bytes
                .cmp(&pb.ram_bytes)
                .then_with(|| pa.cpu_pct.total_cmp(&pb.cpu_pct)),
        };
        if desc { ord.reverse() } else { ord }.then_with(|| pa.pid.cmp(&pb.pid))
    });
}

pub fn filter_ports(ports: &[PortEntry], query: &str) -> Vec<usize> {
    let q = query.trim().to_lowercase();
    if q.is_empty() {
        return (0..ports.len()).collect();
    }
    ports
        .iter()
        .enumerate()
        .filter_map(|(i, p)| if p.search_blob.contains(&q) { Some(i) } else { None })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn mk(pid: u32, name: &str, cpu: f32, ram_mb: u64) -> ProcessEntry {
        ProcessEntry {
            pid,
            ppid: 1,
            name: name.to_string(),
            name_lower: name.to_lowercase(),
            exe_path: String::new(),
            cpu_pct: cpu,
            ram_bytes: ram_mb * 1024 * 1024,
            threads: 4,
            base_priority: 8,
        }
    }

    #[test]
    fn grouped_rows_sum_cpu_ram_and_expand_children() {
        let procs = vec![
            mk(10, "chrome.exe", 4.0, 200),
            mk(11, "chrome.exe", 6.5, 350),
            mk(20, "notepad.exe", 0.5, 20),
        ];
        let empty_exp: HashSet<String> = HashSet::new();
        let empty_pids: HashSet<u32> = HashSet::new();
        let rows = build_process_rows(
            &procs,
            "",
            SortCol::Cpu,
            true,
            true,
            &empty_exp,
            &empty_pids,
            &empty_pids,
        );
        assert_eq!(rows.len(), 2);
        match &rows[0] {
            ProcessRow::Group {
                name,
                member_pids,
                total_cpu,
                total_ram,
                expanded,
                ..
            } => {
                assert_eq!(name, "chrome.exe");
                assert_eq!(member_pids.len(), 2);
                assert!((*total_cpu - 10.5).abs() < 1e-3);
                assert_eq!(*total_ram, 550 * 1024 * 1024);
                assert!(!expanded);
            }
            _ => panic!("expected group row"),
        }

        let mut exp = HashSet::new();
        exp.insert("chrome.exe".to_string());
        let rows_exp = build_process_rows(
            &procs,
            "",
            SortCol::Cpu,
            true,
            true,
            &exp,
            &empty_pids,
            &empty_pids,
        );
        assert_eq!(rows_exp.len(), 4);
        assert!(matches!(rows_exp[1], ProcessRow::Single { is_child: true, .. }));
    }

    #[test]
    fn flat_mode_returns_individual_rows_without_groups() {
        let procs = vec![mk(10, "a.exe", 1.0, 50), mk(11, "a.exe", 2.0, 80)];
        let empty_exp: HashSet<String> = HashSet::new();
        let empty_pids: HashSet<u32> = HashSet::new();
        let rows = build_process_rows(
            &procs,
            "",
            SortCol::Ram,
            true,
            false,
            &empty_exp,
            &empty_pids,
            &empty_pids,
        );
        assert_eq!(rows.len(), 2);
        assert!(matches!(rows[0], ProcessRow::Single { proc_idx: 1, is_child: false }));
    }
}
