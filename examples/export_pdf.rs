//! Exports a Markdown file without opening a window:
//! `cargo run --example export_pdf -- in.md out.pdf`

use std::path::PathBuf;

use nagi::export::html;
use nagi::platform::pdf;

fn main() {
    let mut paths = std::env::args_os().skip(1).map(PathBuf::from);
    let (Some(source), Some(target)) = (paths.next(), paths.next()) else {
        eprintln!("usage: export_pdf INPUT.md OUTPUT.pdf");
        std::process::exit(2);
    };
    let source = std::path::absolute(source).expect("input path");
    let target = std::path::absolute(target).expect("output path");
    let markdown = std::fs::read_to_string(&source).expect("readable input");
    let page = html::page(&markdown, "Export", source.parent(), html::GITHUB_LIGHT);

    gpui_platform::application().run(move |_| {
        pdf::export(&page, &target, |result| match result {
            Ok(()) => std::process::exit(0),
            Err(error) => {
                eprintln!("{error}");
                std::process::exit(1);
            }
        });
    });
}
