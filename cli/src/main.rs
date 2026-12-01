//! `bloodline`: a developer tool for the core: import other formats and inspect files.

use std::fs;
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail};
use bloodline_core::edit::IdSource;
use bloodline_core::file;
use bloodline_core::layout::{self, LayoutOptions};
use bloodline_core::model::{Id, Person, Timestamp, Tree};
use bloodline_core::relationship::Relations;
use bloodline_core::svg;
use clap::{Parser, Subcommand};

#[derive(Parser)]
#[command(
    name = "bloodline",
    version,
    about = "Inspect and convert Bloodline family trees"
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// Import a Family Echo FamilyScript (.txt), GEDCOM (.ged) or GEDZIP (.gdz) file into a new
    /// .bloodline file, with photos found beside it.
    Import {
        input: PathBuf,
        /// Output file (default: the input name with .bloodline).
        #[arg(short, long)]
        output: Option<PathBuf>,
        /// The tree's name (default: the input file name).
        #[arg(short, long)]
        name: Option<String>,
        /// Replace the output file if it exists.
        #[arg(short, long)]
        force: bool,
    },
    /// Export a .bloodline file as GEDCOM 7 (.ged), GEDCOM 5.5.1 or GEDZIP with photos (.gdz).
    Export {
        file: PathBuf,
        output: PathBuf,
        /// Write GEDCOM 5.5.1 instead of 7.0 (for older programs; ignored for .gdz).
        #[arg(long)]
        v551: bool,
    },
    /// Draw the tree around one person as an SVG file.
    RenderSvg {
        file: PathBuf,
        /// Who to centre on: a name, a Family Echo id or a Bloodline id (default: the tree's
        /// starting person).
        #[arg(short, long)]
        focus: Option<String>,
        #[arg(short, long, default_value = "tree.svg")]
        output: PathBuf,
        #[arg(long, default_value_t = 3)]
        parents: u8,
        #[arg(long, default_value_t = 3)]
        children: u8,
        #[arg(long, default_value_t = 1)]
        others: u8,
        /// Show relationship labels under each name.
        #[arg(short, long)]
        labels: bool,
        /// Show photos (or initials) in each box.
        #[arg(long)]
        photos: bool,
    },
    /// List how everyone in the tree is related to one person.
    Relations {
        file: PathBuf,
        #[arg(short, long)]
        focus: Option<String>,
    },
    /// Show what a .bloodline file contains, and any problems in it.
    Info {
        file: PathBuf,
        /// Also list every person.
        #[arg(short, long)]
        people: bool,
    },
}

fn main() -> Result<()> {
    match Cli::parse().command {
        Command::Import {
            input,
            output,
            name,
            force,
        } => import(&input, output, name, force),
        Command::Info { file, people } => info(&file, people),
        Command::Export { file, output, v551 } => {
            let doc = file::open(&file)?.document;
            let gdz = output
                .extension()
                .is_some_and(|e| e.eq_ignore_ascii_case("gdz"));
            let bytes = if gdz {
                bloodline_core::gedcom::export::export_gedzip(&doc)?
            } else {
                let v = if v551 {
                    bloodline_core::gedcom::Version::V551
                } else {
                    bloodline_core::gedcom::Version::V7
                };
                bloodline_core::gedcom::export::export(&doc, v).into_bytes()
            };
            fs::write(&output, bytes)?;
            println!(
                "Exported {} people to {}",
                doc.tree.living_people().count(),
                output.display()
            );
            Ok(())
        }
        Command::RenderSvg {
            file,
            focus,
            output,
            parents,
            children,
            others,
            labels,
            photos,
        } => {
            let opened = file::open(&file)?;
            let tree = &opened.document.tree;
            let focus = find_person(tree, focus.as_deref())?;
            let opts = LayoutOptions {
                parents,
                children,
                others,
                show_labels: labels,
                show_photos: photos,
            };
            let l = layout::layout(tree, focus, &opts);
            fs::write(&output, svg::render(&l, Some(&opened.document)))?;
            println!(
                "Drew {} boxes around {} into {}",
                l.boxes.len(),
                tree.people[&focus].display_name(),
                output.display()
            );
            Ok(())
        }
        Command::Relations { file, focus } => {
            let opened = file::open(&file)?;
            let tree = &opened.document.tree;
            let focus = find_person(tree, focus.as_deref())?;
            let rel = Relations::new(tree, focus);
            let mut rows: Vec<(String, String)> = tree
                .living_people()
                .map(|(id, p)| (rel.describe(*id), p.display_name()))
                .collect();
            rows.sort();
            for (label, name) in rows {
                println!("{label:<36} {name}");
            }
            Ok(())
        }
    }
}

fn import(input: &Path, output: Option<PathBuf>, name: Option<String>, force: bool) -> Result<()> {
    let output = output.unwrap_or_else(|| input.with_extension("bloodline"));
    if output.exists() && !force {
        bail!("{} exists; pass --force to replace it", output.display());
    }
    let mut result =
        bloodline_core::import::from_path(input, &mut IdSource::Random, Timestamp::now())
            .with_context(|| format!("importing {}", input.display()))?;
    if let Some(name) = name {
        result.document.tree.name = name;
    }
    let photos = result.media;
    for w in &result.warnings {
        eprintln!("warning: {w}");
    }
    file::save(&result.document, &output)?;
    let tree = &result.document.tree;
    println!(
        "Imported {} people, {} partnerships, {} parent sets and {} photos into {}",
        tree.people.len(),
        tree.partnerships.len(),
        tree.parent_sets.len(),
        photos,
        output.display()
    );
    Ok(())
}

fn years(p: &Person) -> String {
    let year = |e: &bloodline_core::model::Event| {
        e.date
            .and_then(|d| d.sort_point().year)
            .map(|y| y.to_string())
    };
    match (year(&p.birth), year(&p.death)) {
        (Some(b), Some(d)) => format!("{b}–{d}"),
        (Some(b), None) => format!("b. {b}"),
        (None, Some(d)) => format!("d. {d}"),
        (None, None) => String::new(),
    }
}

fn info(path: &Path, list_people: bool) -> Result<()> {
    let opened = file::open(path).with_context(|| format!("opening {}", path.display()))?;
    let tree = &opened.document.tree;
    let live = |deleted: bool| !deleted;
    println!("{} ({})", tree.name, tree.id);
    println!(
        "format version {}{}",
        tree.version,
        if opened.read_only {
            " (read-only: newer than this tool)"
        } else {
            ""
        }
    );
    println!(
        "people:       {}",
        tree.people
            .values()
            .filter(|p| live(p.meta.deleted))
            .count()
    );
    println!(
        "partnerships: {}",
        tree.partnerships
            .values()
            .filter(|p| live(p.meta.deleted))
            .count()
    );
    println!(
        "parent sets:  {}",
        tree.parent_sets
            .values()
            .filter(|p| live(p.meta.deleted))
            .count()
    );
    println!(
        "media:        {} ({} files)",
        tree.media.values().filter(|m| live(m.meta.deleted)).count(),
        opened.document.media.len()
    );
    println!(
        "fields:       {}",
        tree.fields
            .values()
            .filter(|f| live(f.meta.deleted))
            .count()
    );
    if let Some(focus) = tree.settings.default_focus.and_then(|id| tree.person(id)) {
        println!("starts on:    {}", focus.display_name());
    }
    if list_people {
        let mut people: Vec<_> = tree.living_people().collect();
        people.sort_by_key(|(_, p)| (p.name.surname.clone(), p.name.given.clone()));
        for (id, p) in people {
            println!("  {id}  {}  {}", p.display_name(), years(p));
        }
    }
    if opened.issues.is_empty() {
        println!("no problems found");
    } else {
        println!("{} problems:", opened.issues.len());
        for issue in &opened.issues {
            println!("  {issue}");
        }
    }
    Ok(())
}

/// Finds a person by Bloodline id, Family Echo id or (part of) their name.
fn find_person(tree: &Tree, query: Option<&str>) -> Result<Id> {
    let Some(q) = query else {
        return tree
            .settings
            .default_focus
            .filter(|id| tree.person(*id).is_some())
            .or_else(|| tree.living_people().next().map(|(id, _)| *id))
            .context("the tree has no people");
    };
    if let Ok(id) = q.parse::<Id>()
        && tree.person(id).is_some()
    {
        return Ok(id);
    }
    let q_lower = q.to_lowercase();
    let matches: Vec<(Id, String)> = tree
        .living_people()
        .filter(|(_, p)| {
            p.external_ids.values().any(|v| v == q)
                || p.display_name().to_lowercase().contains(&q_lower)
        })
        .map(|(id, p)| (*id, p.display_name()))
        .collect();
    match matches.as_slice() {
        [(id, _)] => Ok(*id),
        [] => bail!("nobody matches {q:?}"),
        many => {
            let names: Vec<String> = many.iter().map(|(id, n)| format!("  {id}  {n}")).collect();
            bail!(
                "{q:?} matches several people; use an id:\n{}",
                names.join("\n")
            )
        }
    }
}
