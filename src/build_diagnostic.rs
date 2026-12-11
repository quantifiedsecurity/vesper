//! Chroma styling for the source rows in terminal build diagnostics.
use vesper::ast::Diagnostic;
use vesper_highlight::{ChromaPalette, FallbackReason, VesperTokenClass, ansi, tier0_fallback};

const SOURCE_GUTTER: &str = " │ ";
const OVERLAPPING_LOAN: &str = "E0301";
const UNCONSUMED_LINEAR: &str = "E0302";
const UNDERLINE: &str = "\x1b[4m";
const CURLY_UNDERLINE: &str = "\x1b[4:3m";
const MAX_RENDERED_DIAGNOSTIC: usize = 1024 * 1024;
const MAX_HIGHLIGHTED_ROW: usize = 4096;

#[derive(Clone, Copy)]
enum Ownership {
    Loan,
    Linear,
}

fn source_row(line: &str) -> Option<(usize, &str, &str)> {
    let (number, source) = line.split_once(SOURCE_GUTTER)?;
    let number = number.trim_start_matches(' ');
    if number.is_empty()
        || !number.bytes().all(|byte| byte.is_ascii_digit())
        || source.len() > MAX_HIGHLIGHTED_ROW
        || source.chars().any(char::is_control)
    {
        return None;
    }
    let margin = &line[..line.len() - source.len()];
    Some((
        number.parse::<usize>().ok()?.checked_sub(1)?,
        margin,
        source,
    ))
}

pub fn verifier_excerpt(source: &str, offset: usize, dawn: bool) -> Option<String> {
    let before = source.get(..offset)?;
    let after = source.get(offset..)?;
    let start = before.rfind('\n').map_or(0, |newline| newline + 1);
    let end = after
        .find('\n')
        .map_or(source.len(), |newline| offset + newline);
    let line = source.get(start..end)?.trim_end_matches('\r');
    if line.is_empty() || line.len() > MAX_HIGHLIGHTED_ROW || line.chars().any(char::is_control) {
        return None;
    }
    let palette = if dawn {
        ChromaPalette::vesper_dawn()
    } else {
        ChromaPalette::vesper_dusk()
    };
    let highlight = tier0_fallback(line, FallbackReason::NotRequested).ok()?;
    Some(ansi::render(line, &highlight, &palette))
}

pub fn color_diagnostic(
    report: &[u8],
    original: &str,
    diagnostics: &[Diagnostic],
    dawn: bool,
) -> Option<Vec<u8>> {
    if report.len() > MAX_RENDERED_DIAGNOSTIC {
        return None;
    }
    let report = std::str::from_utf8(report).ok()?;
    let palette = if dawn {
        ChromaPalette::vesper_dawn()
    } else {
        ChromaPalette::vesper_dusk()
    };
    let mut output = String::with_capacity(report.len());
    let mut starts = vec![0];
    starts.extend(original.match_indices('\n').map(|(offset, _)| offset + 1));
    let mut diagnostics = diagnostics.iter();
    let mut ownership = None;
    for row in report.split_inclusive('\n') {
        if !row.starts_with(' ') {
            ownership = row
                .strip_prefix('[')
                .and_then(|header| header.split_once(']'))
                .and_then(|(code, _)| {
                    let kind = match code {
                        OVERLAPPING_LOAN => Ownership::Loan,
                        UNCONSUMED_LINEAR => Ownership::Linear,
                        _ => return None,
                    };
                    let diagnostic = diagnostics.find(|diagnostic| diagnostic.code == code);
                    Some((kind, diagnostic))
                });
        }
        let (line, ending) = row
            .strip_suffix('\n')
            .map_or((row, ""), |line| (line, "\n"));
        if let Some((line_number, margin, source)) = source_row(line)
            && let Ok(mut highlight) = tier0_fallback(source, FallbackReason::NotRequested)
        {
            if let Some((ownership, diagnostic)) = ownership {
                let exact_line = starts.get(line_number).copied().filter(|&start| {
                    let end = starts
                        .get(line_number + 1)
                        .copied()
                        .unwrap_or(original.len());
                    original[start..end].trim_end_matches(['\r', '\n']) == source
                });
                for span in &mut highlight.spans {
                    if let (Some(offset), Some(diagnostic)) = (exact_line, diagnostic) {
                        let start = offset + span.start;
                        let end = offset + span.end;
                        span.is_live_linear = std::iter::once(&diagnostic.span)
                            .chain(diagnostic.related.iter().map(|label| &label.span))
                            .any(|range| start < range.end && range.start < end);
                    } else {
                        span.is_live_linear = match ownership {
                            Ownership::Linear => span.class == VesperTokenClass::LinearBinding,
                            Ownership::Loan => matches!(
                                span.class,
                                VesperTokenClass::FieldLeafMut
                                    | VesperTokenClass::FieldLeafRead
                                    | VesperTokenClass::PassModeInOut
                            ),
                        };
                    }
                }
            }
            output.push_str(margin);
            output.push_str(
                &ansi::render(source, &highlight, &palette).replace(UNDERLINE, CURLY_UNDERLINE),
            );
            output.push_str(ending);
        } else {
            output.push_str(row);
        }
        if output.len() > MAX_RENDERED_DIAGNOSTIC {
            return None;
        }
    }
    Some(output.into_bytes())
}
