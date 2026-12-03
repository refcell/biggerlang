use bl_diag::FileId;
use bl_parser::{parse_file, parse_fragment, ParseOptions};
use std::fs;
use std::path::{Path, PathBuf};

fn repo_root() -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR"))
        .parent()
        .unwrap()
        .parent()
        .unwrap()
        .to_path_buf()
}

fn extract_bl_blocks(md: &str) -> Vec<(String, String)> {
    let mut blocks = Vec::new();
    let mut in_block = false;
    let mut info = String::new();
    let mut buf = String::new();
    for line in md.lines() {
        if !in_block {
            if let Some(rest) = line.strip_prefix("```bl") {
                if rest.is_empty() || rest.starts_with(' ') || rest.starts_with('\t') {
                    in_block = true;
                    info = rest.trim().to_string();
                    buf.clear();
                }
            }
        } else if line.trim_end() == "```" {
            blocks.push((info.clone(), buf.clone()));
            in_block = false;
        } else {
            buf.push_str(line);
            buf.push('\n');
        }
    }
    blocks
}

fn collect_md(dir: &Path, out: &mut Vec<PathBuf>) {
    let mut entries: Vec<_> = fs::read_dir(dir)
        .unwrap()
        .filter_map(|e| e.ok())
        .collect();
    entries.sort_by_key(|e| e.path());
    for entry in entries {
        let p = entry.path();
        if p.is_dir() {
            collect_md(&p, out);
        } else if matches!(p.extension().and_then(|e| e.to_str()), Some("md" | "mdx")) {
            out.push(p);
        }
    }
}

#[test]
fn parses_entire_constitution_and_site_corpus() {
    let root = repo_root();
    let mut files = vec![
        root.join("specs/constitution/02-memory-verify-effects-compiler-showcases.md"),
        root.join("README.md"),
    ];
    collect_md(&root.join("site/docs/pages"), &mut files);

    let mut total = 0usize;
    let mut id = 0u32;
    for path in files {
        let text = fs::read_to_string(&path).unwrap();
        for (info, code) in extract_bl_blocks(&text) {
            let flags: Vec<&str> = info.split_whitespace().collect();
            if flags.contains(&"invalid") {
                continue;
            }
            let opts = ParseOptions {
                is_std: flags.contains(&"std"),
            };
            let fid = FileId(id);
            id += 1;
            let res = if flags.contains(&"fragment") {
                parse_fragment(&code, fid, opts)
            } else {
                parse_file(&code, fid, opts).map(|_| ())
            };
            if let Err(diag) = res {
                panic!(
                    "Failed to parse block #{total} in {} (info='{info}'): {diag}\n---CODE---\n{code}",
                    path.display()
                );
            }
            total += 1;
        }
    }
    assert!(
        total >= 101,
        "expected at least 101 BiggerLang blocks in corpus, got {total}"
    );
}

#[test]
fn rejects_syntax_mutants_m07_m20_m21() {
    let root = repo_root();
    let text = fs::read_to_string(
        root.join("specs/constitution/02-memory-verify-effects-compiler-showcases.md"),
    )
    .unwrap();
    let blocks = extract_bl_blocks(&text);
    // The §9c FrameParser showcase is the 5th bl block in Constitution Part 2.
    let frame_parser = blocks
        .iter()
        .map(|(_, c)| c)
        .find(|c| c.contains("pub fn parse_all"))
        .expect("FrameParser showcase not found");

    // M07: @wrap_add(acc, src[i]) -> acc +% src[i] => L010
    let m07 = frame_parser.replace("@wrap_add(acc, src[i])", "acc +% src[i]");
    let d07 = parse_file(&m07, FileId(1), ParseOptions::default()).unwrap_err();
    assert_eq!(d07.code, "L010", "M07: {d07}");

    // M20: forall(k in ...) -> forall k in ... => P001
    let m20 = frame_parser.replace(
        "forall(k in 0..out.count: out.items[k].body.hi <= src.len)",
        "forall k in 0..out.count: out.items[k].body.hi <= src.len",
    );
    let d20 = parse_file(&m20, FileId(2), ParseOptions::default()).unwrap_err();
    assert_eq!(d20.code, "P001", "M20: {d20}");

    // M21: drop ';' after fail .TooMany => P001
    let m21 = frame_parser.replace("fail .TooMany;", "fail .TooMany");
    let d21 = parse_file(&m21, FileId(3), ParseOptions::default()).unwrap_err();
    assert_eq!(d21.code, "P001", "M21: {d21}");
}
