pub(crate) mod consts;
pub(crate) mod convert;
pub(crate) mod entities;
pub(crate) mod scan;
pub(crate) mod selector;
#[cfg(not(any(test, feature = "grouped")))]
pub mod splitter;
pub(crate) mod tags;
pub(crate) mod tailwind;
pub mod types;
pub(crate) mod url;

use convert::ConvertState;

// Re-export the public option/config types at the crate root so `use mdream::*`
// pulls in everything needed to call `html_to_markdown` without reaching into
// the `types` module.
pub use types::{
  CleanConfig, ExtractionConfig, FilterConfig, FrontmatterConfig, HtmlToMarkdownOptions,
  IsolateMainConfig, MdreamResult, OutputFormat, PluginConfig, TagOverrideConfig, TailwindConfig,
};

/// Resolve a tag name to the ID that `TagOverrideConfig::alias_tag_id` takes.
pub use consts::get_tag_id;

/// Convert HTML to Markdown in a single pass.
#[cfg(feature = "markdown")]
pub fn html_to_markdown(html: &str, options: HtmlToMarkdownOptions) -> String {
  html_to_format(html, options, OutputFormat::Markdown)
}

/// Convert HTML to readable plain text in a single pass.
#[cfg(feature = "text")]
pub fn html_to_text(html: &str, options: HtmlToMarkdownOptions) -> String {
  html_to_format(html, options, OutputFormat::Text)
}

/// Convert HTML to allowlisted semantic HTML in a single pass.
#[cfg(feature = "html")]
pub fn html_to_html(html: &str, options: HtmlToMarkdownOptions) -> String {
  html_to_format(html, options, OutputFormat::Html)
}

/// Convert HTML to the requested output format in a single pass.
pub fn html_to_format(html: &str, options: HtmlToMarkdownOptions, format: OutputFormat) -> String {
  html_to_format_result(html, options, format).markdown
}

/// Convert HTML to Markdown with full results (extraction, frontmatter).
#[cfg(feature = "markdown")]
pub fn html_to_markdown_result(html: &str, options: HtmlToMarkdownOptions) -> MdreamResult {
  html_to_format_result(html, options, OutputFormat::Markdown)
}

/// Convert HTML to plain text with full results (extraction, frontmatter).
#[cfg(feature = "text")]
pub fn html_to_text_result(html: &str, options: HtmlToMarkdownOptions) -> MdreamResult {
  html_to_format_result(html, options, OutputFormat::Text)
}

/// Input bytes per reserved output byte for a one-shot conversion.
const OUTPUT_RESERVE_DIVISOR: usize = 3;
use convert::STREAM_START_CAPACITY;
const MIN_ONE_SHOT_CAPACITY: usize = 1024;
const MAX_ONE_SHOT_CAPACITY: usize = 256 * 1024;

/// Convert HTML to the requested format with full results (extraction, frontmatter).
pub fn html_to_format_result(
  html: &str,
  options: HtmlToMarkdownOptions,
  format: OutputFormat,
) -> MdreamResult {
  let state = ConvertState::new(options, one_shot_capacity(html.len()), format);
  convert_with_state(html, state)
}

/// Reserve low: output runs from a tenth of the input to over half.
fn one_shot_capacity(html_len: usize) -> usize {
  (html_len / OUTPUT_RESERVE_DIVISOR).clamp(MIN_ONE_SHOT_CAPACITY, MAX_ONE_SHOT_CAPACITY)
}

// The fuzz oracle uses the same renderer, with size-driven text flushes disabled.
#[cfg(fuzzing)]
pub fn html_to_markdown_without_text_flush(
  html: &str,
  options: HtmlToMarkdownOptions,
) -> MdreamResult {
  let mut state = ConvertState::new(options, 4096, OutputFormat::Markdown);
  state.disable_text_run_flush = true;
  convert_with_state(html, state)
}

fn convert_with_state(html: &str, mut state: ConvertState) -> MdreamResult {
  let consumed = state.process_html(html);
  state.finalize(&html[consumed..]);

  let extracted = take_extracted(&mut state);
  let frontmatter = state.frontmatter();

  MdreamResult {
    markdown: state.get_markdown(),
    extracted,
    frontmatter,
    truncated: state.truncated,
  }
}

fn take_extracted(state: &mut ConvertState) -> Option<Vec<types::ExtractedElement>> {
  if !state.has_extraction() {
    return None;
  }
  let results = std::mem::take(&mut state.extraction_results);
  if results.is_empty() {
    None
  } else {
    Some(results)
  }
}

/// Streaming HTML-to-Markdown converter.
///
/// Feed chunks of HTML via `process_chunk()`, then call `finish()` for remaining output.
pub struct MarkdownStreamProcessor {
  state: ConvertState,
  buffer: String,
}

impl MarkdownStreamProcessor {
  #[cfg(feature = "markdown")]
  pub fn new(options: HtmlToMarkdownOptions) -> Self {
    Self::new_with_format(options, OutputFormat::Markdown)
  }

  /// Create a streaming converter for the requested output format.
  pub fn new_with_format(options: HtmlToMarkdownOptions, format: OutputFormat) -> Self {
    let mut state = ConvertState::new(options, STREAM_START_CAPACITY, format);
    // One-shot conversion does not pay for link hold bookkeeping.
    state.streaming = true;
    Self {
      state,
      buffer: String::new(),
    }
  }

  /// Like `new`, but with draining disabled (drain-transparency test only).
  #[cfg(test)]
  pub(crate) fn new_drain_disabled(options: HtmlToMarkdownOptions) -> Self {
    let mut me = Self::new(options);
    me.state.disable_drain = true;
    me
  }

  pub fn process_chunk(&mut self, chunk: &str) -> String {
    if self.buffer.is_empty() {
      let consumed = self.state.process_html(chunk);
      self.buffer.push_str(&chunk[consumed..]);
    } else {
      self.buffer.push_str(chunk);
      // Draining only what was consumed leaves a token still waiting for its
      // terminator in place, rather than recopying it every chunk.
      let consumed = self.state.process_html(&self.buffer);
      self.buffer.drain(..consumed);
      convert::release_stream_slack(&mut self.buffer);
    }
    self.state.get_markdown_chunk()
  }

  /// Whether [`HtmlToMarkdownOptions::max_node_bytes`] has fired so far. `false`
  /// guarantees the output matches an uncapped conversion; `true` is conservative,
  /// since dropping an unemitted attribute costs no output.
  pub fn truncated(&self) -> bool {
    self.state.truncated
  }

  /// Frontmatter entries the frontmatter plugin collected. `None` when the
  /// plugin is off. Complete once `finish()` returns.
  pub fn frontmatter(&self) -> Option<Vec<(String, String)>> {
    self.state.frontmatter()
  }

  /// Elements the extraction plugin matched, drained on each call. `None`
  /// when nothing matched. Complete once `finish()` returns.
  pub fn take_extracted(&mut self) -> Option<Vec<types::ExtractedElement>> {
    take_extracted(&mut self.state)
  }

  pub fn finish(&mut self) -> String {
    let buffer = std::mem::take(&mut self.buffer);
    let consumed = if buffer.is_empty() {
      0
    } else {
      self.state.process_html(&buffer)
    };
    self.state.finalize(&buffer[consumed..]);
    self.state.get_final_markdown_chunk()
  }
}

/// One conversion with the fast paths on or off, for differential tests.
#[cfg(any(test, fuzzing))]
mod fast_path_diff {
  use super::{ConvertState, HtmlToMarkdownOptions, MarkdownStreamProcessor, OutputFormat};

  pub fn convert(
    html: &str,
    options: HtmlToMarkdownOptions,
    format: OutputFormat,
    fast: bool,
  ) -> String {
    let mut state = ConvertState::new(options, super::one_shot_capacity(html.len()), format);
    state.fast_paths = fast;
    super::convert_with_state(html, state).markdown
  }

  pub fn stream(
    chunks: &[&str],
    options: HtmlToMarkdownOptions,
    format: OutputFormat,
    fast: bool,
  ) -> String {
    let mut processor = MarkdownStreamProcessor::new_with_format(options, format);
    processor.state.fast_paths = fast;
    let mut out = String::new();
    for chunk in chunks {
      out.push_str(&processor.process_chunk(chunk));
    }
    out.push_str(&processor.finish());
    out
  }
}

#[cfg(fuzzing)]
pub mod fuzz_bridge {
  pub use super::fast_path_diff::{
    convert as convert_with_fast_paths, stream as stream_with_fast_paths,
  };
  use super::{HtmlToMarkdownOptions, MarkdownStreamProcessor, OutputFormat};

  pub fn new_drain_disabled(
    options: HtmlToMarkdownOptions,
    format: OutputFormat,
  ) -> MarkdownStreamProcessor {
    let mut processor = MarkdownStreamProcessor::new_with_format(options, format);
    processor.state.disable_drain = true;
    processor
  }
}

#[cfg(test)]
mod stream_slack {
  //! An idle stream holds about what it still owes, not its high-water mark.
  use super::MarkdownStreamProcessor;
  use crate::convert::{SLACK_FLOOR, SLACK_TRIGGER};

  /// Most capacity a drained buffer with under `SLACK_FLOOR` live bytes keeps.
  const IDLE_CAPACITY: usize = SLACK_TRIGGER * SLACK_FLOOR;

  #[test]
  fn output_buffer_shrinks_after_held_block_drains() {
    let mut processor = MarkdownStreamProcessor::new(Default::default());
    let mut out = processor.process_chunk(&format!("<p><strong>{}", "x ".repeat(320_000)));
    assert!(
      processor.state.buffer.capacity() > SLACK_FLOOR,
      "{}",
      processor.state.buffer.capacity()
    );
    out.push_str(&processor.process_chunk("</strong></p><p>after</p>"));
    assert!(
      processor.state.buffer.capacity() <= IDLE_CAPACITY,
      "capacity {} for {} live bytes",
      processor.state.buffer.capacity(),
      processor.state.buffer.len()
    );
    out.push_str(&processor.finish());
    assert!(out.ends_with("x**\n\nafter"), "{}", &out[out.len() - 20..]);
  }

  #[test]
  fn carry_buffer_shrinks_after_appended_chunk() {
    let mut processor = MarkdownStreamProcessor::new(Default::default());
    processor.process_chunk("<p>a</p><di");
    assert_eq!(processor.buffer, "<di");
    processor.process_chunk(&format!("v>{}</div><sp", "y".repeat(256 * 1024)));
    assert_eq!(processor.buffer, "<sp");
    assert!(
      processor.buffer.capacity() <= IDLE_CAPACITY,
      "{}",
      processor.buffer.capacity()
    );
  }

  /// A working set under the floor is not shrunk and regrown on every drain.
  #[test]
  fn small_working_set_keeps_capacity_across_drains() {
    let html = format!(
      "<h2>Intro</h2><blockquote>{}</blockquote>",
      "<p>Words in a paragraph.</p>".repeat(4096)
    );
    let mut processor = MarkdownStreamProcessor::new(Default::default());
    let (mut out, mut peak) = (String::new(), 0);
    for chunk in html.as_bytes().chunks(1024) {
      out.push_str(&processor.process_chunk(std::str::from_utf8(chunk).unwrap()));
      let capacity = processor.state.buffer.capacity();
      assert!(capacity >= peak, "capacity fell from {peak} to {capacity}");
      peak = capacity;
    }
    assert!(
      peak > 4096,
      "the held quote never outgrew the start capacity: {peak}"
    );
    out.push_str(&processor.finish());
    assert!(
      out.ends_with("> Words in a paragraph."),
      "{}",
      &out[out.len() - 30..]
    );
  }

  /// A drain after a block just above the floor keeps the capacity the next
  /// block regrows to.
  #[test]
  fn block_above_floor_keeps_capacity_after_drain() {
    let block = format!("<p>{}</p>", "word ".repeat(14_000));
    let mut processor = MarkdownStreamProcessor::new(Default::default());
    processor.process_chunk(&block);
    processor.process_chunk(&block);
    let capacity = processor.state.buffer.capacity();
    assert!(capacity > SLACK_FLOOR, "{capacity}");
  }
}

#[cfg(test)]
mod drain_equiv {
  //! Draining must be byte-transparent: same streamed output with it on or off,
  //! for any input at any chunk size. The corpus includes the rewrite-after-yield
  //! constructs (autolink text==url, self-link headings, redundant `[url](url)`)
  //! that diverge from one-shot but must stay drain-invariant.

  use super::MarkdownStreamProcessor;
  use super::types::{CleanConfig, HtmlToMarkdownOptions};

  const CORPUS: &[&str] = &[
    // Breadth: chunk-invariant cases.
    "<h1>Title</h1><p>Para one.</p><p>Para <strong>two</strong>.</p>",
    "<ul><li>a</li><li>b<ul><li>b1</li><li>b2</li></ul></li></ul>",
    r#"<p>See <a href="https://example.com">Example</a> and <a href="https://x.io">the X site</a>.</p>"#,
    "<blockquote><p>quote</p><blockquote><p>nested</p></blockquote></blockquote><p>after</p>",
    "<pre><code>let x = 1;\nlet y = 2;</code></pre><p>done</p>",
    "<table><tr><th>A</th><th>B</th></tr><tr><td>1</td><td>2</td></tr></table>",
    r#"<h2>Section</h2><p>text with a <a href="/rel">relative</a> link</p>"#,
    // Nested emphasis across stream drains.
    r#"<p>long lead text a<strong>b <em><a href="/x">c</a></em></strong>d and more</p>"#,
    r#"<blockquote><p>x<br>y<strong><a href="/x">b</a></strong>c</p></blockquote>"#,
    // An emphasis closer following a block inside its element.
    r#"<div>long lead a<strong><a href="/x">b</a><div>c</div></strong>d</div><p>next</p>"#,
    // Rewrite-after-yield constructs.
    r#"<p>Visit <a href="https://x.io">https://x.io</a> today.</p>"#,
    r##"<h2><a href="#section">Section</a></h2><p>body</p>"##,
    r#"<p>link <a href="https://example.com">https://example.com</a> end</p>"#,
    // A block between the anchors keeps both open at once, so the link hold
    // must cover the outer bracket too, not just the innermost one.
    r##"<h2><a href="#x">pre<div><a href="/b">y</a></a></div></h2>"##,
    // Nested deep enough that the continuation indent alone outgrows the
    // retained tail: the cut then lands inside the indent the block separation
    // reads, and the paragraph break collapses to a space.
    "<li><ul><li><ul><li><ul><li><ul><li><ul><li><p>q<br>\n<p>X",
  ];

  fn stream(html: &str, chunk: usize, opts: HtmlToMarkdownOptions, disable_drain: bool) -> String {
    let mut p = if disable_drain {
      MarkdownStreamProcessor::new_drain_disabled(opts)
    } else {
      MarkdownStreamProcessor::new(opts)
    };
    let mut out = String::new();
    for c in html.as_bytes().chunks(chunk) {
      out.push_str(&p.process_chunk(std::str::from_utf8(c).unwrap()));
    }
    out.push_str(&p.finish());
    out
  }

  fn safe_clean() -> CleanConfig {
    // Everything except `fragments`, which needs the whole buffer (drain gated off).
    CleanConfig {
      urls: true,
      fragments: false,
      empty_links: true,
      redundant_links: true,
      self_link_headings: true,
      empty_images: true,
      empty_link_text: true,
    }
  }

  #[test]
  fn drain_is_byte_transparent() {
    for &html in CORPUS {
      for opts in [
        HtmlToMarkdownOptions::default(),
        HtmlToMarkdownOptions::default().with_wrap_width(12),
        HtmlToMarkdownOptions {
          clean: Some(safe_clean()),
          ..Default::default()
        },
      ] {
        for chunk in [1usize, 3, 7, 64, html.len().max(1)] {
          let drained = stream(html, chunk, opts.clone(), false);
          let undrained = stream(html, chunk, opts.clone(), true);
          assert_eq!(
            drained, undrained,
            "drain changed output: chunk={chunk} html={html:?}"
          );
        }
      }
    }
  }

  #[test]
  fn closing_a_skipped_link_releases_the_yielded_prefix() {
    let options = HtmlToMarkdownOptions {
      clean: Some(safe_clean()),
      ..Default::default()
    };
    let mut processor = MarkdownStreamProcessor::new(options);

    for _ in 0..10_000 {
      let _ = processor.process_chunk(r##"<a href="#">x<span></span>"##);
      let _ = processor.process_chunk("</a>");
    }

    assert!(
      processor.state.buffer.len() < 1024,
      "yielded skipped links accumulated {} buffered bytes",
      processor.state.buffer.len()
    );
  }
}

#[cfg(test)]
mod dropped_raw_text {
  use super::MarkdownStreamProcessor;
  use super::types::HtmlToMarkdownOptions;

  fn stream(parts: &[&str], keep: bool) -> String {
    let mut processor = MarkdownStreamProcessor::new(HtmlToMarkdownOptions::default());
    processor.state.keep_dropped_raw_text = keep;
    let mut out = String::new();
    for part in parts {
      out.push_str(&processor.process_chunk(part));
    }
    out.push_str(&processor.finish());
    out
  }

  // Skipping means the text node a buffered run would complete never exists;
  // its absence must not reach the output.
  #[test]
  fn skipping_dropped_raw_text_never_changes_output() {
    let bodies = [
      "",
      " ",
      " \n\t ",
      "x",
      " x ",
      "a &amp; b",
      "é",
      " é ",
      "1 < 2",
      "</x>",
      "<p>t</p>",
    ];
    let wrappers = [
      ("", ""),
      ("x", "y"),
      ("<p>a ", " b</p>"),
      ("<p>", "</p>"),
      ("<li>", "c</li>"),
      ("<pre>", "\nx</pre>"),
      ("<blockquote>", " q</blockquote>"),
      ("<a href=\"/x\">", "t</a>"),
      ("<h2>", " h</h2>"),
      ("<table><tr><td>", " c</td></tr></table>"),
    ];
    let mut docs = Vec::new();
    for tag in [
      "noscript", "iframe", "noframes", "noembed", "datalist", "style",
    ] {
      for body in bodies {
        for (open, close) in wrappers {
          docs.push(format!("{open}<{tag}>{body}</{tag}>{close}<p> after</p>"));
        }
      }
      docs.push(format!("<p>a<{tag}>x</{}  >b</p>", tag.to_uppercase()));
      docs.push(format!("<p>a <{tag}> </{tag}><{tag}>x</{tag}> b</p>"));
      docs.push(format!("<p>a<{tag}>x</{tag}x>y"));
      docs.push(format!("<p>a<{tag}>x</{}", &tag[..tag.len() - 1]));
    }
    for html in &docs {
      for split in (0..=html.len()).filter(|&split| html.is_char_boundary(split)) {
        let parts = [&html[..split], &html[split..]];
        assert_eq!(
          stream(&parts, false),
          stream(&parts, true),
          "html={html:?} split={split}"
        );
      }
    }
  }
}

#[cfg(test)]
mod ignored_declarations {
  use super::MarkdownStreamProcessor;
  use super::types::HtmlToMarkdownOptions;

  pub(super) fn stream(parts: &[&str], cap: usize) -> (String, bool, usize) {
    let mut processor = MarkdownStreamProcessor::new(HtmlToMarkdownOptions {
      max_node_bytes: cap,
      ..Default::default()
    });
    let mut out = String::new();
    let mut carried = 0;
    for part in parts {
      out.push_str(&processor.process_chunk(part));
      carried = carried.max(processor.buffer.len());
    }
    out.push_str(&processor.finish());
    (out, processor.truncated(), carried)
  }

  // Carrying the declaration would make every chunk re-read it from `<!`.
  #[test]
  fn a_huge_declaration_is_not_carried() {
    let body = "x".repeat(1536 * 1024);
    for (open, close) in [
      ("<!--", "-->"),
      ("<!DOCTYPE ", ">"),
      ("<!x", ">"),
      ("<![CDATA[", "]]>"),
    ] {
      let html = format!("<p>a</p>{open}{body}{close}<p>b</p>");
      for cap in [0, 1024 * 1024] {
        for chunk in [1000, 4096] {
          let parts: Vec<&str> = html
            .as_bytes()
            .chunks(chunk)
            .map(|c| std::str::from_utf8(c).unwrap())
            .collect();
          let (out, truncated, carried) = stream(&parts, cap);
          let case = format!("{open} cap={cap} chunk={chunk}");
          assert_eq!(out, "a\n\nb", "{case}");
          assert!(!truncated, "{case}");
          assert!(carried <= "<![CDATA".len(), "{case}: carried {carried}");
        }
      }
    }
  }

  // Skipping resumes a different scanner than a one-shot parse, so every split
  // of every short body must end the declaration at the same byte.
  #[test]
  fn a_declaration_ends_at_the_same_byte_at_every_split() {
    for (open, alphabet) in [("<!--", "-!>a"), ("<!x", "-!>a"), ("<![CDATA[", "]>a-")] {
      let mut bodies = vec![String::new()];
      let mut last = bodies.clone();
      for _ in 0..6 {
        last = last
          .iter()
          .flat_map(|b| alphabet.chars().map(move |c| format!("{b}{c}")))
          .collect();
        bodies.extend(last.iter().cloned());
      }
      for body in &bodies {
        let html = format!("a{open}{body}b");
        let expected = stream(&[&html], 0);
        for split in 0..=html.len() {
          let actual = stream(&[&html[..split], &html[split..]], 0);
          assert_eq!(actual.0, expected.0, "html={html:?} split={split}");
          assert!(!actual.1, "html={html:?} split={split}");
        }
      }
    }
  }

  #[test]
  fn comment_text_inside_rawtext_stays_text() {
    for html in [
      "<textarea>a<!--b</textarea>c",
      "<textarea>a<!--b-->c</textarea>d",
    ] {
      let expected = stream(&[html], 0);
      assert!(
        expected.0.contains("<!--b"),
        "html={html:?}: {:?}",
        expected.0
      );
      for split in 0..=html.len() {
        let actual = stream(&[&html[..split], &html[split..]], 0);
        assert_eq!(actual.0, expected.0, "html={html:?} split={split}");
      }
    }
  }
}

#[cfg(test)]
mod end_tag_junk {
  use super::ignored_declarations::stream;

  fn parts(html: &str, chunk: usize) -> Vec<&str> {
    html
      .as_bytes()
      .chunks(chunk)
      .map(|c| std::str::from_utf8(c).unwrap())
      .collect()
  }

  // Past its name an end tag is waiting only for `>`, so carrying it would make
  // every chunk re-read it from `</`.
  #[test]
  fn junk_after_an_end_tag_name_is_not_carried() {
    let junk = "x".repeat(1536 * 1024);
    for html in [
      format!("<p>a</p {junk}>b"),
      format!("<p>a</p q=\"{junk}>\">b"),
      format!("<div><p>a</div {junk}>b"),
      format!("<textarea>a</textarea {junk}>b"),
    ] {
      let expected = stream(&[&html], 0).0;
      for cap in [0, 1024 * 1024] {
        for chunk in [1000, 4096] {
          let (out, truncated, carried) = stream(&parts(&html, chunk), cap);
          let case = format!("{:.24} cap={cap} chunk={chunk}", html);
          assert_eq!(out, expected, "{case}");
          assert!(!truncated, "{case}");
          assert!(carried <= "</textarea".len(), "{case}: carried {carried}");
        }
      }
    }
  }

  // Dropping resumes a different scanner than a one-shot parse, so every split
  // must end the tag at the same byte, and input ending inside it loses nothing.
  #[test]
  fn an_end_tag_ends_at_the_same_byte_at_every_split() {
    for (open, close) in [
      ("<p>", "</p"),
      ("<div><p>", "</div"),
      ("<textarea>", "</textarea"),
    ] {
      for junk in ["", " ", "/", " a", " a=\">\"", " a='>'", " \"", "/ '>"] {
        for tail in [">b", ""] {
          let html = format!("{open}a{close}{junk}{tail}");
          let expected = stream(&[&html], 0);
          for split in 0..=html.len() {
            let actual = stream(&[&html[..split], &html[split..]], 0);
            assert_eq!(actual.0, expected.0, "html={html:?} split={split}");
            assert!(!actual.1, "html={html:?} split={split}");
          }
        }
      }
    }
  }
}

#[cfg(test)]
mod fast_path_parity {
  //! Turning the fast paths off must not change a byte, in any format.

  use super::fast_path_diff::{convert, stream};
  use super::types::{
    CleanConfig, FilterConfig, FrontmatterConfig, HtmlToMarkdownOptions, IsolateMainConfig,
    OutputFormat, PluginConfig, TagOverrideConfig, TailwindConfig,
  };

  fn option_sets() -> Vec<(&'static str, HtmlToMarkdownOptions, OutputFormat)> {
    let base = HtmlToMarkdownOptions::default;
    let minimal = || HtmlToMarkdownOptions {
      clean: Some(CleanConfig::all()),
      plugins: Some(PluginConfig {
        frontmatter: Some(FrontmatterConfig::default()),
        isolate_main: Some(IsolateMainConfig),
        tailwind: Some(TailwindConfig),
        filter: Some(FilterConfig {
          exclude: Some(vec!["nav".into(), "footer".into(), "form".into()]),
          ..Default::default()
        }),
        ..Default::default()
      }),
      ..Default::default()
    };
    vec![
      ("default", base(), OutputFormat::Markdown),
      ("text", base(), OutputFormat::Text),
      ("text minimal", minimal(), OutputFormat::Text),
      (
        "text capped",
        HtmlToMarkdownOptions {
          max_node_bytes: 512,
          ..Default::default()
        },
        OutputFormat::Text,
      ),
      (
        "text wrap",
        HtmlToMarkdownOptions {
          wrap_width: 40,
          ..Default::default()
        },
        OutputFormat::Text,
      ),
      ("html", base(), OutputFormat::Html),
      ("minimal", minimal(), OutputFormat::Markdown),
      (
        "clean+origin",
        HtmlToMarkdownOptions {
          origin: Some("https://example.com/docs/page".into()),
          clean: Some(CleanConfig::all()),
          ..Default::default()
        },
        OutputFormat::Markdown,
      ),
      (
        "wrap",
        HtmlToMarkdownOptions {
          wrap_width: 40,
          ..Default::default()
        },
        OutputFormat::Markdown,
      ),
      (
        "capped",
        HtmlToMarkdownOptions {
          max_node_bytes: 512,
          ..Default::default()
        },
        OutputFormat::Markdown,
      ),
    ]
  }

  const SNIPPETS: &[&str] = &[
    "<p>a <i>b</i> c<b>d</b>e <a href=\"/x\" title=\"T\">link] text</a> f</p>",
    "<table><tr><td>a|b</td><td> c </td></tr></table><blockquote>q > r</blockquote>",
    "<ul><li>one <span> two </span></li><li># not heading</li><li>1. not list</li></ul>",
    "<dl><dt>t</dt><dd>d *x*</dd></dl><details><summary>s</summary>\n\nbody _y_</details>",
    "<pre><code>a  b</code></pre><p>x<br>y</p><figure><img alt=a><figcaption>cap</figcaption></figure>",
    "<p>&amp; &lt;b&gt; &#91;x&#93; caf\u{e9} \u{4e2d}\u{6587}</p><h2> spaced  heading </h2><hr>",
    "<div><p>a</p>  <p>b</p></div><p>   </p><span> </span>trailing <em> </em>end",
    // Several text nodes in `<pre>`: leading newlines, entities, a blank `<pre>`.
    "<pre><code>\n\n  let a<span class=\"k\">=</span>&amp;b &lt;c&gt; 1<span> </span>2\n\n  </code></pre><pre>   </pre><p>x</p>",
    // The same `<pre>` text inside a list item, a quote and a table cell.
    "<ul><li><pre><code>one\n  <span>two</span></code></pre></li></ul><blockquote><pre>q <b>r</b> 2.</pre></blockquote><table><tr><td><pre><code>c <i>d</i></code></pre></td></tr></table>",
    "<pre>1<span>2</span>&#50;<b>)</b>\n3<span>.4</span><div>x</div> y &amp; <span>z</span></pre>",
    "<p>a <my-w>b <x-y>c</x-y> d</my-w> e</p><h2>Head <x-h>h</x-h></h2><ul><li><x-l>one</x-l></li><li>two <x-l> three </x-l></li></ul>",
    "<blockquote><svg><path d=\"M0\"/></svg> q <x-q>r</x-q></blockquote><table><tr><td><x-c>c</x-c></td><td> <x-c> d </x-c></td></tr></table>",
    "<pre><x-code>a  b</x-code></pre><p>z <x-w>one<x-w>two</x-w>three</x-w></p><details><summary><x-s>s</x-s></summary>body <x-b> b</x-b></details>",
    "<p><strong>a<x-w>b</strong>c</x-w>d <x-open>unclosed <em>e</em></p><p>after</p>",
  ];

  fn fixtures() -> Vec<String> {
    let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/fixtures");
    let mut docs: Vec<String> = std::fs::read_dir(dir)
      .expect("fixtures dir")
      .filter_map(|entry| {
        let path = entry.ok()?.path();
        (path.extension()? == "html").then(|| std::fs::read_to_string(path).expect("fixture"))
      })
      .collect();
    docs.extend(SNIPPETS.iter().map(|s| (*s).to_string()));
    docs
  }

  fn chunks(html: &str, size: usize) -> Vec<&str> {
    let mut out = Vec::new();
    let mut start = 0;
    while start < html.len() {
      let mut end = (start + size).min(html.len());
      while !html.is_char_boundary(end) {
        end += 1;
      }
      out.push(&html[start..end]);
      start = end;
    }
    out
  }

  #[test]
  fn fast_paths_match_general_paths() {
    let docs = fixtures();
    assert!(docs.len() > SNIPPETS.len(), "fixtures were found");
    for (name, options, format) in option_sets() {
      for (i, html) in docs.iter().enumerate() {
        let slow = convert(html, options.clone(), format, false);
        let fast = convert(html, options.clone(), format, true);
        assert!(slow == fast, "one-shot mismatch: options={name} doc={i}");
        for size in [7, 4096] {
          let parts = chunks(html, size);
          let slow = stream(&parts, options.clone(), format, false);
          let fast = stream(&parts, options.clone(), format, true);
          assert!(
            slow == fast,
            "stream mismatch: options={name} doc={i} chunk={size}"
          );
        }
      }
    }
  }

  /// Text that isolate-main or the filter excludes skips the copy and decode
  /// on the plain fast path. Each document must match the general path, both
  /// one-shot and streamed at every chunk size, with entities and whitespace
  /// inside excluded text and text right after an excluded subtree.
  #[test]
  fn excluded_text_fast_path_matches_general_path() {
    let filter = |exclude: &[&str]| FilterConfig {
      exclude: Some(exclude.iter().map(|tag| (*tag).to_string()).collect()),
      ..Default::default()
    };
    let option_sets = [
      (
        "isolate",
        HtmlToMarkdownOptions {
          plugins: Some(PluginConfig {
            isolate_main: Some(IsolateMainConfig),
            ..Default::default()
          }),
          ..Default::default()
        },
      ),
      (
        "filter inline",
        HtmlToMarkdownOptions {
          plugins: Some(PluginConfig {
            filter: Some(filter(&["span", "nav"])),
            ..Default::default()
          }),
          ..Default::default()
        },
      ),
      (
        "isolate+filter",
        HtmlToMarkdownOptions {
          plugins: Some(PluginConfig {
            isolate_main: Some(IsolateMainConfig),
            filter: Some(filter(&["span", "footer", "b"])),
            ..Default::default()
          }),
          ..Default::default()
        },
      ),
    ];
    let docs = [
      // With <main>: excluded nav and footer around the main text.
      "<nav>Menu &amp; <b>x</b></nav><main><h1>Title</h1><p>a <span>hidden &amp; x</span> <i>b</i> c</p></main><footer>F  &copy;</footer>  tail",
      // Without <main>: text is skipped until the first heading.
      "<div><span> skip &amp; me </span>   <h2>Head</h2><p>text &lt;<em>x</em> y</p></div><span>  </span>tail",
      // Whitespace-only runs and text right after excluded subtrees.
      "<header>  x  &amp;  </header>  after  <p>  </p>  <b> </b>  <h1>T</h1>\n<p>q &nbsp; r</p>",
      "<p>one <span>two &amp; three</span> four <b>five</b> <span> </span>six</p>",
      "<p>a<span> </span>  b</p><div>  <span>   </span> </div>",
      "<main><p>x</p></main><main><span>y &amp;</span> z</main>",
      // Excluded leading blanks.
      "<h2><span hidden><img> </span> t</h2>",
      "<li><a><img> <h2></a> t",
    ];
    for (name, options) in option_sets {
      for format in [OutputFormat::Markdown, OutputFormat::Text] {
        for (i, html) in docs.iter().enumerate() {
          let slow = convert(html, options.clone(), format, false);
          let fast = convert(html, options.clone(), format, true);
          assert!(
            slow == fast,
            "one-shot mismatch: options={name} format={format:?} doc={i}"
          );
          for size in [1, 3, 7, 4096] {
            let parts = chunks(html, size);
            let streamed_fast = stream(&parts, options.clone(), format, true);
            let streamed_slow = stream(&parts, options.clone(), format, false);
            assert!(
              streamed_slow == streamed_fast,
              "stream mismatch: options={name} format={format:?} doc={i} chunk={size}"
            );
            assert!(
              streamed_fast == fast,
              "stream differs from one-shot: options={name} format={format:?} doc={i} chunk={size}"
            );
          }
        }
      }
    }
  }

  /// Snippets where overridden and plain tags sit side by side: nested inline
  /// markup, links both inside and around overridden tags, lists, headings,
  /// code, tables, quotes, images, breaks and empty elements.
  const OVERRIDE_SNIPPETS: &[&str] = &[
    "<p>a <em>b</em> c <strong>d</strong> e</p>",
    "<p><a href=\"/x\">link <em>in</em> text</a> and <em><a href=\"/y\">out</a></em></p>",
    "<ul><li>one <em>two</em></li><li><strong>three</strong> <a href=\"/z\">four</a></li></ul><ol><li><em>x</em></li></ol>",
    "<h2>Head <em>er</em></h2><h3><a href=\"/h\">linked</a></h3><blockquote><p>q <em>x</em></p><p>r</p></blockquote>",
    "<pre><code>a <em>b</em></code></pre><p>inline <code>c <em>d</em></code> end</p>",
    "<table><tr><th><em>h</em></th><th>h2</th></tr><tr><td><a href=\"/c\">c</a></td><td><strong>d</strong></td></tr></table>",
    "<p><img src=\"/i.png\" alt=\"pic\"> <em><img src=\"/j.png\" alt=\"\"></em><br><em></em><strong> </strong>end</p>",
    "<p>x<br>y <em>z</em><br/><strong>w</strong></p>",
    "<blockquote>Q <em>a</em><blockquote><p><strong>nested</strong></p></blockquote></blockquote><p>after</p>",
    "<p>para <p>with <p><em>implicit</em></p>",
    "<div><p>a <a href=\"/d\">b <em>c</em></a></p><p><em>d</em></p></div>",
    "<p><em>1</em><em>2</em><strong><em>3</em></strong><video><source><em>v</em></video></p>",
    "<video><em>x</em></video><x-box>boxed <em>and <strong>b</strong></em></x-box><b>bold</b> <i>it</i>",
    "<p>a <b>bold</b> <x-alias>alias</x-alias> <em>emph</em> <strong><x-box>c</x-box></strong></p>",
    "<dl><dt><em>t</em></dt><dd>d <a href=\"/q\">q</a></dd></dl><details><summary><em>s</em></summary>body <strong>x</strong></details>",
    "<p><a href=\"/e\"></a><em></em><a href=\"#frag\">f</a> <a href=\"https://x\"><img alt=\"i\" src=\"a\"></a></p>",
    "<p>  spaced <em> e </em> <strong>\n s \n</strong>tail</p>",
    "<p>text <p style=\"x\">paragraph <span><em>sp</em></span></p><hr><li>loose</li>",
    "<figure><img src=\"f\" alt=\"f\"><figcaption><em>cap</em> words</figcaption></figure><p>after</p>",
    "<p>a<em>b</em>c<strong>d</strong>e</p>",
    "<p>&amp; <em>&lt;b&gt;</em> [x] <a href=\"/b\">[bracket]</a> <code>k</code></p>",
  ];

  /// Override sets for the differential test. Each names one tag or key, so
  /// every other tag in the document keeps its fast path.
  fn override_sets() -> Vec<(&'static str, Vec<(String, TagOverrideConfig)>)> {
    let one = |key: &str, config: TagOverrideConfig| vec![(key.to_string(), config)];
    vec![
      ("em wrap", one("em", TagOverrideConfig::wrap("_", "_"))),
      (
        "em exit only",
        one(
          "em",
          TagOverrideConfig {
            exit: Some("!".into()),
            ..Default::default()
          },
        ),
      ),
      ("a wrap", one("a", TagOverrideConfig::wrap("<", ">"))),
      ("code wrap", one("code", TagOverrideConfig::wrap("`", "`"))),
      (
        "li inline",
        one(
          "li",
          TagOverrideConfig {
            is_inline: Some(true),
            ..Default::default()
          },
        ),
      ),
      (
        "p spacing",
        one(
          "p",
          TagOverrideConfig {
            spacing: Some([1, 1]),
            ..Default::default()
          },
        ),
      ),
      (
        "blockquote enter",
        one(
          "blockquote",
          TagOverrideConfig {
            enter: Some("Q ".into()),
            ..Default::default()
          },
        ),
      ),
      (
        "strong enter and exit",
        one(
          "strong",
          TagOverrideConfig {
            enter: Some("*".into()),
            exit: Some("*".into()),
            ..Default::default()
          },
        ),
      ),
      (
        "video absent from documents",
        one("video", TagOverrideConfig::wrap("[v]", "[/v]")),
      ),
      (
        "custom key",
        one("x-box", TagOverrideConfig::wrap("<<", ">>")),
      ),
      (
        "built-in alias",
        one("b", TagOverrideConfig::alias("strong")),
      ),
      (
        "custom alias",
        one("x-alias", TagOverrideConfig::alias("em")),
      ),
      (
        "mixed",
        vec![
          ("em".into(), TagOverrideConfig::wrap("_", "_")),
          (
            "li".into(),
            TagOverrideConfig {
              is_inline: Some(true),
              ..Default::default()
            },
          ),
          (
            "p".into(),
            TagOverrideConfig {
              spacing: Some([1, 1]),
              ..Default::default()
            },
          ),
          ("x-box".into(), TagOverrideConfig::wrap("<<", ">>")),
          ("video".into(), TagOverrideConfig::wrap("[v]", "[/v]")),
        ],
      ),
    ]
  }

  #[test]
  fn fast_paths_match_general_paths_with_overrides() {
    for (name, overrides) in override_sets() {
      for clean in [false, true] {
        for format in [OutputFormat::Markdown, OutputFormat::Text] {
          let options = || HtmlToMarkdownOptions {
            clean: clean.then(CleanConfig::all),
            plugins: Some(PluginConfig {
              tag_overrides: Some(overrides.clone()),
              ..Default::default()
            }),
            ..Default::default()
          };
          for (i, html) in OVERRIDE_SNIPPETS.iter().enumerate() {
            let slow = convert(html, options(), format, false);
            let fast = convert(html, options(), format, true);
            assert!(
              slow == fast,
              "one-shot mismatch: overrides={name} clean={clean} format={format:?} doc={i}"
            );
            for size in [7, 4096] {
              let parts = chunks(html, size);
              let slow = stream(&parts, options(), format, false);
              let fast = stream(&parts, options(), format, true);
              assert!(
                slow == fast,
                "stream mismatch: overrides={name} clean={clean} format={format:?} doc={i} chunk={size}"
              );
            }
          }
        }
      }
    }
  }

  /// `<li>` shapes for the item fast path: markers, empty and nested items,
  /// breaks and blocks that end an item, skipped siblings, and isolated main.
  const LI_SNIPPETS: &[&str] = &[
    r#"<ul><li>a</li><li>b</li></ul>"#,
    r#"<ol start="5"><li>a</li><li>b</li></ol>"#,
    r#"<ol start="0"><li>a</li></ol>"#,
    r#"<ol start="999999999999"><li>a</li></ol>"#,
    r#"<ol><li>a<ol start="3"><li>b</li></ol></li></ol>"#,
    "<ul><li></li></ul>",
    "<p>x</p><ul><li></li></ul>",
    "<div>x<ul><li></li></ul></div>",
    "<ul><li>   </li><li>x</li></ul>",
    "<ul><li>a<br></li><li>b</li></ul>",
    "<ul><li>a<br><br></li></ul>",
    "<ul><li>a<br><p>b</p></li></ul>",
    "<ul><li><p>a</p><p>b</p></li><li>c</li></ul>",
    "<ul><li><h2>x</h2></li>y</ul>",
    "<ul><li><h2>x</h2></li><li>y</li></ul>",
    "<ul><li>a<hr></li><li>b</li></ul>",
    "<ul><li><hr></li></ul>",
    "<ul><li><blockquote>q</blockquote></li><li>x</li></ul>",
    "<ul><li><pre><code>x\ny</code></pre></li><li>z</li></ul>",
    "<ul><li><code>a</li><li>b</code></li></ul>",
    "<ul><li><em>x</li><li>y</em></ul>",
    "<ul><li><em></em></li><li>x</li></ul>",
    r#"<ul><li><a href="x">a</li><li>b</a></li></ul>"#,
    r##"<ul><li><a href="#"></a></li></ul>"##,
    "<ul><li>a</li> text <li>b</li></ul>",
    "<ul><li>a</li><!-- c --><li>b</li></ul>",
    "<ul><li>a</li><script>x</script><li>b</li></ul>",
    "<li>a</li><li>b</li>",
    "<div><li>a</li><li>b</li></div>",
    "<ul><li><li>x</li></li></ul>",
    "<table><tr><td><ul><li>a</li><li>b</li></ul></td></tr></table>",
    r#"<ul><li><img alt="x" src="y"></li></ul>"#,
    r#"<ul><li><input type="checkbox" checked> task</li></ul>"#,
    "<ul><li>a<ul><li>b</li></ul></li><li>c</li></ul>",
    "<ul><li><blockquote><ul><li>q</li></ul></blockquote></li><li>r</li></ul>",
    r#"<ol><li>a</li><li>b<ol start="2"><li>c</li></ol></li></ol>"#,
    "<ul><li>a\n</li>\n<li>  b  </li></ul>",
    "<figure><figcaption><ul><li>x</li></ul></figcaption></figure>",
    "<details><summary>s</summary><ul><li>x</li></ul></details>",
    "<address>a</address><ul><li>x</li></ul>",
    "<main><ul><li>a</li></ul></main><ul><li>b</li></ul>",
    "<header>h</header><ul><li>a</li></ul><main><ul><li>b</li></ul></main>",
  ];

  /// Plain `<li>` output must match the general path under every option that
  /// reaches it: clean, the node-byte cap, isolated main, and a tag override on
  /// `ul` (li keeps its fast path) or on `li` (li takes the general path).
  #[test]
  fn li_fast_path_matches_general_path() {
    let overrides: [(&str, Vec<(String, TagOverrideConfig)>); 3] = [
      ("no override", Vec::new()),
      (
        "ul override",
        vec![("ul".into(), TagOverrideConfig::wrap("[", "]"))],
      ),
      (
        "li override",
        vec![("li".into(), TagOverrideConfig::wrap("(", ")"))],
      ),
    ];
    for (ov_name, ov) in &overrides {
      for clean in [false, true] {
        for max_node_bytes in [0, 16, 64] {
          for isolate_main in [false, true] {
            for format in [OutputFormat::Markdown, OutputFormat::Text] {
              let options = || HtmlToMarkdownOptions {
                clean: clean.then(CleanConfig::all),
                max_node_bytes,
                plugins: Some(PluginConfig {
                  isolate_main: isolate_main.then_some(IsolateMainConfig),
                  tag_overrides: (!ov.is_empty()).then(|| ov.clone()),
                  ..Default::default()
                }),
                ..Default::default()
              };
              for (i, html) in LI_SNIPPETS.iter().enumerate() {
                let label = format!(
                  "overrides={ov_name} clean={clean} max={max_node_bytes} \
                   isolate={isolate_main} format={format:?} doc={i}"
                );
                let slow = convert(html, options(), format, false);
                let fast = convert(html, options(), format, true);
                assert!(slow == fast, "one-shot mismatch: {label}");
                for size in [1, 2, 3, 7, 4096] {
                  let parts = chunks(html, size);
                  let slow = stream(&parts, options(), format, false);
                  let fast = stream(&parts, options(), format, true);
                  assert!(slow == fast, "stream mismatch: {label} chunk={size}");
                }
              }
            }
          }
        }
      }
    }
  }

  /// `<li>` overrides that keep the item fast path (`is_inline` alone) and ones
  /// that send it to the general path (spacing, enter, exit), alone and with
  /// overrides on other tags. Fast and general output must match, one-shot and
  /// streamed, in Markdown and Text.
  #[test]
  fn li_override_fast_path_matches_general_path() {
    let li = |config: TagOverrideConfig| ("li".to_string(), config);
    let inline = || TagOverrideConfig {
      is_inline: Some(true),
      ..Default::default()
    };
    let block = || TagOverrideConfig {
      is_inline: Some(false),
      ..Default::default()
    };
    let spacing = || TagOverrideConfig {
      spacing: Some([1, 1]),
      ..Default::default()
    };
    let enter = || TagOverrideConfig {
      enter: Some("(".into()),
      ..Default::default()
    };
    let exit = || TagOverrideConfig {
      exit: Some(")".into()),
      ..Default::default()
    };
    let all = || TagOverrideConfig {
      enter: Some("(".into()),
      exit: Some(")".into()),
      spacing: Some([0, 0]),
      is_inline: Some(true),
      ..Default::default()
    };
    let around = || -> Vec<(String, TagOverrideConfig)> {
      vec![
        ("ul".into(), TagOverrideConfig::wrap("[", "]")),
        ("ol".into(), TagOverrideConfig::wrap("{", "}")),
        ("em".into(), TagOverrideConfig::wrap("_", "_")),
      ]
    };
    let with_around = |mut ovs: Vec<(String, TagOverrideConfig)>, config: TagOverrideConfig| {
      ovs.push(li(config));
      ovs.extend(around());
      ovs
    };
    let overrides: Vec<(&str, Vec<(String, TagOverrideConfig)>)> = vec![
      ("li is_inline", vec![li(inline())]),
      ("li is_inline false", vec![li(block())]),
      ("li spacing", vec![li(spacing())]),
      ("li enter", vec![li(enter())]),
      ("li exit", vec![li(exit())]),
      ("li all", vec![li(all())]),
      (
        "li is_inline with ul ol em",
        with_around(Vec::new(), inline()),
      ),
      ("li enter with ul ol em", with_around(Vec::new(), enter())),
      (
        "li spacing with ul ol em",
        with_around(Vec::new(), spacing()),
      ),
      (
        "li is_inline with alias elsewhere",
        vec![
          li(inline()),
          ("x-alias".into(), TagOverrideConfig::alias("em")),
        ],
      ),
    ];
    for (name, ov) in &overrides {
      for format in [OutputFormat::Markdown, OutputFormat::Text] {
        for clean in [false, true] {
          let options = || HtmlToMarkdownOptions {
            clean: clean.then(CleanConfig::all),
            plugins: Some(PluginConfig {
              tag_overrides: Some(ov.clone()),
              ..Default::default()
            }),
            ..Default::default()
          };
          for (i, html) in LI_SNIPPETS.iter().enumerate() {
            let label = format!("overrides={name} clean={clean} format={format:?} doc={i}");
            let slow = convert(html, options(), format, false);
            let fast = convert(html, options(), format, true);
            assert!(slow == fast, "one-shot mismatch: {label}");
            for size in [1, 3, 7, 4096] {
              let parts = chunks(html, size);
              let slow = stream(&parts, options(), format, false);
              let fast = stream(&parts, options(), format, true);
              assert!(slow == fast, "stream mismatch: {label} chunk={size}");
            }
          }
        }
      }
    }
  }
}

#[cfg(test)]
mod capped_pre_text {
  use super::types::{HtmlToMarkdownOptions, OutputFormat};
  use super::{MarkdownStreamProcessor, html_to_format};

  /// A capped `<pre>` run must not report whitespace the cap dropped.
  #[test]
  fn a_capped_pre_run_keeps_the_dropped_space_out_of_whitespace_state() {
    let html = "<li><pre>H s</pre><p>T";
    let options = || HtmlToMarkdownOptions {
      wrap_width: 24,
      max_node_bytes: 1,
      ..Default::default()
    };
    assert_eq!(html_to_format(html, options(), OutputFormat::Text), "H\nT");
    for size in 1..=html.len() {
      let mut processor = MarkdownStreamProcessor::new_with_format(options(), OutputFormat::Text);
      let mut out = String::new();
      for piece in html.as_bytes().chunks(size) {
        out.push_str(&processor.process_chunk(std::str::from_utf8(piece).unwrap()));
      }
      out.push_str(&processor.finish());
      assert_eq!(out, "H\nT", "chunk={size}");
    }
  }
}

#[cfg(any(test, feature = "grouped"))]
mod grouping;
#[cfg(any(test, feature = "grouped"))]
pub use grouping::{GroupChild, GroupedList, GroupedLists, GroupedStream};

// Keep the extra splitter argument private to builds that use grouping.
#[cfg(any(test, feature = "grouped"))]
#[path = "splitter.rs"]
mod splitter_impl;
#[cfg(any(test, feature = "grouped"))]
pub mod splitter {
  pub use super::splitter_impl::*;

  /// Split Markdown on headings, horizontal rules and size limits.
  pub fn split_markdown(markdown: &str, opts: &SplitterOptions) -> Vec<MarkdownChunk> {
    super::splitter_impl::split_markdown(markdown, opts, false)
  }
}
