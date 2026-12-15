//! Rust-side checks for the option mapping and panic guard.

use std::ffi::CString;

use pyo3::exceptions::{PyTypeError, PyValueError};
use pyo3::prelude::*;
use pyo3::types::PyDict;

use mdream::get_tag_id;
use mdream::types::OutputFormat;

use super::options::parse_options;
use super::stream::MarkdownStream;
use super::{catch_panic, convert};

// ── Option mapping ──

fn dict_of<'py>(py: Python<'py>, src: &str) -> Bound<'py, PyDict> {
  let code = CString::new(src).expect("valid dict literal");
  py.eval(&code, None, None)
    .expect("valid dict literal")
    .cast_into::<PyDict>()
    .expect("options must be a dict")
}

#[test]
fn none_options_yield_defaults() {
  Python::attach(|_py| {
    let (opts, format) = parse_options(None).expect("default options");
    assert!(opts.origin.is_none());
    assert_eq!(opts.wrap_width, 0);
    assert_eq!(opts.max_node_bytes, 0);
    assert!(opts.clean.is_none());
    assert!(opts.plugins.is_none());
    assert_eq!(format, OutputFormat::Markdown);
  });
}

#[test]
fn empty_link_text_can_be_opted_out() {
  Python::attach(|py| {
    let (opts, _) = parse_options(Some(&dict_of(
      py,
      r#"{"clean": {"empty_link_text": False}}"#,
    )))
    .expect("options should parse");
    assert!(!opts.clean.expect("clean").empty_link_text);
    let (opts, _) = parse_options(Some(&dict_of(py, r#"{"clean": None}"#))).expect("options");
    assert!(opts.clean.is_none());
  });
}

#[test]
fn unknown_top_level_key_is_rejected() {
  Python::attach(|py| {
    let err = parse_options(Some(&dict_of(py, r#"{"nope": 1}"#))).unwrap_err();
    assert!(err.is_instance_of::<PyValueError>(py), "{err}");
    let msg = err.to_string();
    assert!(msg.contains("Unknown option key 'nope'"), "{msg}");
    assert!(
      msg.contains("valid keys are: clean, format, max_node_bytes, origin, plugins, wrap_width"),
      "{msg}"
    );
  });
}

#[test]
fn unknown_key_at_every_level_is_rejected() {
  Python::attach(|py| {
    for (src, valid) in [
      (
        r#"{"clean": {"nope": True}}"#,
        "empty_images, empty_link_text, empty_links, fragments, redundant_links, self_link_headings, urls",
      ),
      (
        r#"{"plugins": {"nope": 1}}"#,
        "extraction, filter, frontmatter, isolate_main, tag_overrides, tailwind",
      ),
      (
        r#"{"plugins": {"filter": {"nope": 1}}}"#,
        "exclude, include, process_children",
      ),
      (
        r#"{"plugins": {"frontmatter": {"nope": 1}}}"#,
        "additional_fields, meta_fields",
      ),
      (r#"{"plugins": {"extraction": {"nope": 1}}}"#, "selectors"),
      (
        r#"{"plugins": {"tag_overrides": {"x": {"nope": 1}}}}"#,
        "alias, collapses_inner_white_space, enter, exit, is_inline, is_self_closing, spacing",
      ),
    ] {
      let err = parse_options(Some(&dict_of(py, src))).unwrap_err();
      assert!(err.is_instance_of::<PyValueError>(py), "{src}: {err}");
      let msg = err.to_string();
      assert!(msg.contains("Unknown option key 'nope'"), "{src}: {msg}");
      assert!(msg.contains(valid), "{src}: {msg}");
    }
  });
}

#[test]
fn bad_format_and_negative_numbers_are_value_errors() {
  Python::attach(|py| {
    {
      let src = r#"{"format": "pdf"}"#;
      let err = parse_options(Some(&dict_of(py, src))).unwrap_err();
      assert!(err.is_instance_of::<PyValueError>(py), "{src}: {err}");
      assert!(err.to_string().contains("Invalid format 'pdf'"), "{src}");
    }
    for src in [r#"{"wrap_width": -5}"#, r#"{"max_node_bytes": -1}"#] {
      let err = parse_options(Some(&dict_of(py, src))).unwrap_err();
      assert!(err.is_instance_of::<PyValueError>(py), "{src}: {err}");
      assert!(err.to_string().contains("non-negative"), "{src}");
    }
  });
}

#[test]
fn wrong_value_types_are_type_errors() {
  Python::attach(|py| {
    for src in [
      r#"{"origin": 5}"#,
      r#"{"wrap_width": "80"}"#,
      r#"{"clean": "all"}"#,
      r#"{"plugins": []}"#,
      r#"{"clean": {"urls": "yes"}}"#,
      r#"{"plugins": {"filter": {"include": "h1"}}}"#,
    ] {
      let err = parse_options(Some(&dict_of(py, src))).unwrap_err();
      assert!(err.is_instance_of::<PyTypeError>(py), "{src}: {err}");
    }
    let err = parse_options(Some(&dict_of(py, r#"{1: "origin"}"#))).unwrap_err();
    assert!(err.is_instance_of::<PyTypeError>(py), "{err}");
  });
}

#[test]
fn tag_override_alias_resolves_eagerly() {
  Python::attach(|py| {
    let (opts, _) = parse_options(Some(&dict_of(
      py,
      r#"{"plugins": {"tag_overrides": {"my-em": {"alias": "em"}}}}"#,
    )))
    .expect("options should parse");
    let overrides = opts
      .plugins
      .expect("plugins")
      .tag_overrides
      .expect("overrides");
    let config = overrides
      .iter()
      .find(|(name, _)| name == "my-em")
      .map(|(_, config)| config)
      .expect("override present");
    assert_eq!(config.alias_tag_id, get_tag_id("em"));

    let err = parse_options(Some(&dict_of(
      py,
      r#"{"plugins": {"tag_overrides": {"x": {"alias": "not-a-tag"}}}}"#,
    )))
    .unwrap_err();
    assert!(err.is_instance_of::<PyValueError>(py), "{err}");
    assert!(
      err.to_string().contains("Unknown tag name 'not-a-tag'"),
      "{err}"
    );
  });
}

#[test]
fn full_options_dict_maps_field_for_field() {
  Python::attach(|py| {
    let (opts, format) = parse_options(Some(&dict_of(
      py,
      r#"{
        "origin": "https://example.com",
        "wrap_width": 20,
        "max_node_bytes": 4096,
        "format": "text",
        "clean": {"urls": True, "fragments": True},
        "plugins": {
          "filter": {"exclude": ["nav"], "process_children": True},
          "isolate_main": True,
          "frontmatter": {"additional_fields": {"custom": "kept"}, "meta_fields": ["author"]},
          "tailwind": True,
          "extraction": {"selectors": ["h1", "h2"]},
          "tag_overrides": {"my-em": {"alias": "em", "spacing": [1, 2]}},
        },
      }"#,
    )))
    .expect("options should parse");
    assert_eq!(opts.origin.as_deref(), Some("https://example.com"));
    assert_eq!(opts.wrap_width, 20);
    assert_eq!(opts.max_node_bytes, 4096);
    assert_eq!(format, OutputFormat::Text);
    let clean = opts.clean.expect("clean");
    assert!(clean.urls && clean.fragments);
    assert!(!clean.empty_links);
    assert!(!clean.empty_link_text);
    let plugins = opts.plugins.expect("plugins");
    let filter = plugins.filter.expect("filter");
    assert_eq!(filter.exclude.as_deref(), Some(&["nav".to_string()][..]));
    assert_eq!(filter.process_children, Some(true));
    assert!(plugins.isolate_main.is_some());
    assert!(plugins.tailwind.is_some());
    let frontmatter = plugins.frontmatter.expect("frontmatter");
    assert_eq!(
      frontmatter.additional_fields.as_deref(),
      Some(&[("custom".to_string(), "kept".to_string())][..])
    );
    assert_eq!(
      frontmatter.meta_fields.as_deref(),
      Some(&["author".to_string()][..])
    );
    let extraction = plugins.extraction.expect("extraction");
    assert_eq!(extraction.selectors, ["h1".to_string(), "h2".to_string()]);
    let overrides = plugins.tag_overrides.expect("tag_overrides");
    let config = overrides
      .iter()
      .find(|(name, _)| name == "my-em")
      .map(|(_, config)| config)
      .expect("override present");
    assert_eq!(config.spacing, Some([1, 2]));
    assert_eq!(config.alias_tag_id, get_tag_id("em"));
  });
}

// ── Panic guard ──

#[test]
fn panics_become_runtime_errors() {
  let prev = std::panic::take_hook();
  std::panic::set_hook(Box::new(|_| {}));
  let err = catch_panic::<_, ()>(|| panic!("boom brace")).unwrap_err();
  std::panic::set_hook(prev);
  Python::attach(|py| {
    assert!(
      err.is_instance_of::<pyo3::exceptions::PyRuntimeError>(py),
      "{err}"
    );
  });
}

// ── Smoke: one-shot and streaming through the binding layer ──

#[test]
fn one_shot_convert_and_stream_join() {
  Python::attach(|py| {
    let html = String::from("<h1>Hi</h1><p>Some <strong>bold</strong> text.</p>");
    let result = convert(py, html.clone(), None).expect("convert");
    assert_eq!(result.markdown, "# Hi\n\nSome **bold** text.");
    assert!(!result.truncated);

    let mut stream = MarkdownStream::new(None).expect("stream");
    let split = 8;
    let mut streamed = stream
      .process_chunk(py, html[..split].to_string())
      .expect("chunk");
    streamed.push_str(
      &stream
        .process_chunk(py, html[split..].to_string())
        .expect("chunk"),
    );
    streamed.push_str(&stream.finish(py).expect("finish"));
    assert_eq!(streamed, result.markdown);
  });
}
