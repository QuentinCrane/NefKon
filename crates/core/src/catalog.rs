use crate::{Result, decode::is_raw};
use std::{
    collections::HashMap,
    path::{Path, PathBuf},
};

#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Edits {
    pub rating: u8,
    pub red: bool,
    pub ev: f32,
}

#[derive(Clone, Default)]
pub struct Filter {
    pub pair: bool,
    pub red: bool,
    pub stars: Option<u8>,
}

#[derive(Debug, PartialEq)]
pub struct Item {
    pub path: PathBuf,
    pub jpeg: Option<PathBuf>,
}

pub fn scan(dir: &Path) -> Result<Vec<PathBuf>> {
    let mut files = Vec::new();
    for entry in std::fs::read_dir(dir)? {
        let entry = entry?;
        if !entry.file_type()?.is_file() {
            continue;
        }
        let path = entry.path();
        if is_raw(&path) || is_jpeg(&path) || has_extension(&path, &["tiff", "tif"]) {
            files.push(path);
        }
    }
    files.sort();
    Ok(files)
}
fn has_extension(path: &Path, extensions: &[&str]) -> bool {
    path.extension()
        .is_some_and(|ext| extensions.iter().any(|name| ext.eq_ignore_ascii_case(name)))
}
fn is_jpeg(path: &Path) -> bool {
    has_extension(path, &["jpg", "jpeg"])
}

pub fn visible(files: &[PathBuf], edits: &HashMap<PathBuf, Edits>, filter: &Filter) -> Vec<Item> {
    // Only merge unambiguous pairs within a single folder. Keep both identities.
    let mut groups = HashMap::<_, (Vec<&PathBuf>, Vec<&PathBuf>)>::new();
    if filter.pair {
        for file in files {
            if let Some(stem) = file.file_stem() {
                let pair = groups
                    .entry((file.parent(), stem.to_ascii_lowercase()))
                    .or_default();
                if is_raw(file) {
                    pair.0.push(file);
                } else if is_jpeg(file) {
                    pair.1.push(file);
                }
            }
        }
    }
    let mut matches = HashMap::new();
    let mut hidden = std::collections::HashSet::new();
    for (raws, jpegs) in groups.values() {
        if let ([raw], [jpg]) = (raws.as_slice(), jpegs.as_slice()) {
            matches.insert(*raw, *jpg);
            hidden.insert(*jpg);
        }
    }
    files
        .iter()
        .filter(|file| !hidden.contains(*file))
        .filter_map(|file| {
            let e = edits.get(file).copied().unwrap_or_default();
            if filter.red && !e.red || filter.stars.is_some_and(|s| s != e.rating) {
                return None;
            }
            Some(Item {
                path: file.clone(),
                jpeg: matches.get(file).map(|p| (*p).clone()),
            })
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn selection_sequence() {
        let mut paths = vec![PathBuf::from("4305.JPG")];
        for i in [4301, 4333, 4335, 4345, 4356, 4365, 4376, 4387, 4393, 4405] {
            for ext in ["NEF", "jpg"] {
                paths.push(format!("{i}.{ext}").into());
            }
        }
        let edits = HashMap::from([
            (
                "4335.NEF".into(),
                Edits {
                    red: true,
                    ..Default::default()
                },
            ),
            (
                "4345.NEF".into(),
                Edits {
                    red: true,
                    rating: 3,
                    ev: 0.,
                },
            ),
        ]);
        let mut f = Filter::default();
        assert_eq!(visible(&paths, &edits, &f).len(), 21);
        f.pair = true;
        let all = visible(&paths, &edits, &f);
        assert_eq!(all.len(), 11);
        assert_eq!(all.iter().filter(|v| v.jpeg.is_some()).count(), 10);
        f.red = true;
        assert_eq!(visible(&paths, &edits, &f).len(), 2);
        f.stars = Some(3);
        let keep = visible(&paths, &edits, &f);
        assert_eq!(keep.len(), 1);
        assert_eq!(keep[0].path, Path::new("4345.NEF"));
    }
    #[test]
    fn no_ambiguous_merge() {
        let files = ["a/x.NEF", "b/x.jpg", "a/x.jpeg", "a/X.JPG"].map(PathBuf::from);
        assert_eq!(
            visible(
                &files,
                &HashMap::new(),
                &Filter {
                    pair: true,
                    ..Default::default()
                }
            )
            .len(),
            4
        );
    }
}
