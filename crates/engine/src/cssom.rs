// SPDX-License-Identifier: AGPL-3.0-or-later
//! What scripts may ask about CSS: which properties there are, whether a
//! value is one a property takes, and what a shorthand stands for.

use std::collections::HashSet;
use std::sync::OnceLock;

use crate::css::{self, Cv, Token};
use crate::values;

/// Longhands, then shorthands, of today's browsers, less what a page would
/// be wrong to rely on here (see `css::supports_decl`).
const LONGHANDS: &str = "accent-color align-content align-items align-self animation-composition animation-delay animation-direction \
animation-duration animation-fill-mode animation-iteration-count animation-name animation-play-state animation-timing-function appearance aspect-ratio \
backface-visibility background-attachment background-blend-mode background-clip background-color background-image background-origin \
background-position-x background-position-y background-repeat background-size baseline-source block-size border-block-end-color border-block-end-style \
border-block-end-width border-block-start-color border-block-start-style border-block-start-width border-bottom-color border-bottom-left-radius \
border-bottom-right-radius border-bottom-style border-bottom-width border-collapse border-end-end-radius border-end-start-radius \
border-image-outset border-image-repeat border-image-slice border-image-source border-image-width border-inline-end-color border-inline-end-style \
border-inline-end-width border-inline-start-color border-inline-start-style border-inline-start-width border-left-color border-left-style \
border-left-width border-right-color border-right-style border-right-width border-spacing border-start-end-radius border-start-start-radius \
border-top-color border-top-left-radius border-top-right-radius border-top-style border-top-width bottom box-decoration-break box-shadow box-sizing \
break-after break-before break-inside caption-side caret-color clear clip clip-path clip-rule color color-adjust color-interpolation \
color-interpolation-filters color-scheme column-count column-fill column-gap column-rule-color column-rule-style column-rule-width column-span \
column-width contain contain-intrinsic-block-size contain-intrinsic-height contain-intrinsic-inline-size contain-intrinsic-width content \
content-visibility counter-increment counter-reset counter-set cursor cx cy d direction display dominant-baseline empty-cells fill fill-opacity \
fill-rule filter flex-basis flex-direction flex-grow flex-shrink flex-wrap float flood-color flood-opacity font-family font-feature-settings \
font-kerning font-language-override font-optical-sizing font-palette font-size font-size-adjust font-stretch font-style font-synthesis-position \
font-synthesis-small-caps font-synthesis-style font-synthesis-weight font-variant-alternates font-variant-caps font-variant-east-asian \
font-variant-ligatures font-variant-numeric font-variant-position font-variation-settings font-weight forced-color-adjust grid-auto-columns \
grid-auto-flow grid-auto-rows grid-column-end grid-column-start grid-row-end grid-row-start grid-template-areas grid-template-columns \
grid-template-rows height hyphenate-character hyphens image-orientation image-rendering ime-mode inline-size inset-block-end inset-block-start \
inset-inline-end inset-inline-start isolation justify-content justify-items justify-self left letter-spacing lighting-color line-break line-height \
list-style-image list-style-position list-style-type margin-block-end margin-block-start margin-bottom margin-inline-end margin-inline-start \
margin-left margin-right margin-top marker-end marker-mid marker-start mask-clip mask-composite mask-image mask-mode mask-origin mask-position-x \
mask-position-y mask-repeat mask-size mask-type math-style max-block-size max-height max-inline-size max-width min-block-size min-height \
min-inline-size min-width mix-blend-mode object-fit object-position offset-anchor offset-distance offset-path offset-position offset-rotate opacity \
order outline-color outline-offset outline-style outline-width overflow-anchor overflow-block overflow-clip-margin overflow-inline overflow-wrap \
overflow-x overflow-y overscroll-behavior-block overscroll-behavior-inline overscroll-behavior-x overscroll-behavior-y padding-block-end \
padding-block-start padding-bottom padding-inline-end padding-inline-start padding-left padding-right padding-top page paint-order perspective \
perspective-origin pointer-events position print-color-adjust quotes r resize right rotate row-gap ruby-align ruby-position rx ry scale \
scroll-behavior scroll-margin-block-end scroll-margin-block-start scroll-margin-bottom scroll-margin-inline-end scroll-margin-inline-start \
scroll-margin-left scroll-margin-right scroll-margin-top scroll-padding-block-end scroll-padding-block-start scroll-padding-bottom \
scroll-padding-inline-end scroll-padding-inline-start scroll-padding-left scroll-padding-right scroll-padding-top scroll-snap-align \
scroll-snap-stop scroll-snap-type scrollbar-color scrollbar-gutter scrollbar-width shape-image-threshold shape-margin shape-outside shape-rendering \
stop-color stop-opacity stroke stroke-dasharray stroke-dashoffset stroke-linecap stroke-linejoin stroke-miterlimit stroke-opacity stroke-width \
tab-size table-layout text-align text-align-last text-anchor text-combine-upright text-decoration-color text-decoration-line \
text-decoration-skip-ink text-decoration-style text-decoration-thickness text-emphasis-color text-emphasis-position text-emphasis-style \
text-indent text-justify text-orientation text-overflow text-rendering text-shadow text-transform text-underline-offset text-underline-position \
text-wrap-mode text-wrap-style top touch-action transform transform-box transform-origin transform-style transition-behavior transition-delay \
transition-duration transition-property transition-timing-function translate unicode-bidi user-select vector-effect vertical-align visibility \
white-space-collapse width will-change word-break word-spacing writing-mode x y z-index zoom";

const SHORTHANDS: &str = "all animation background background-position border border-block border-block-color border-block-end border-block-start \
border-block-style border-block-width border-bottom border-color border-image border-inline border-inline-color border-inline-end \
border-inline-start border-inline-style border-inline-width border-left border-radius border-right border-style border-top border-width \
column-rule columns contain-intrinsic-size flex flex-flow font font-synthesis font-variant gap grid grid-area grid-column grid-column-gap grid-gap \
grid-row grid-row-gap grid-template inset inset-block inset-inline list-style margin margin-block margin-inline marker mask mask-position offset \
outline overflow overscroll-behavior padding padding-block padding-inline page-break-after page-break-before page-break-inside place-content \
place-items place-self scroll-margin scroll-margin-block scroll-margin-inline scroll-padding scroll-padding-block scroll-padding-inline \
text-decoration text-emphasis text-wrap transition white-space word-wrap";

/// Properties that also go by a name with `-webkit-` in front.
const WEBKIT: &str = "align-content align-items align-self animation animation-delay animation-direction animation-duration animation-fill-mode \
animation-iteration-count animation-name animation-play-state animation-timing-function appearance backface-visibility background-clip \
background-origin background-size border-bottom-left-radius border-bottom-right-radius border-radius border-top-left-radius border-top-right-radius \
box-shadow box-sizing clip-path filter flex flex-basis flex-direction flex-flow flex-grow flex-shrink flex-wrap justify-content mask mask-clip \
mask-composite mask-image mask-origin mask-position mask-position-x mask-position-y mask-repeat mask-size order perspective perspective-origin \
transform transform-origin transform-style transition transition-delay transition-duration transition-property transition-timing-function \
user-select";

/// These have nothing else to go by.
const ONLY_WEBKIT: &str = "-webkit-box-align -webkit-box-direction -webkit-box-flex -webkit-box-orient -webkit-box-pack -webkit-line-clamp \
-webkit-text-fill-color -webkit-text-security -webkit-text-stroke -webkit-text-stroke-color -webkit-text-stroke-width";

pub fn longhands() -> impl Iterator<Item = &'static str> {
    LONGHANDS.split_ascii_whitespace()
}

pub fn shorthands() -> impl Iterator<Item = &'static str> {
    SHORTHANDS.split_ascii_whitespace()
}

/// Names with `-webkit-` that mean the property without it.
pub fn aliases() -> impl Iterator<Item = &'static str> {
    WEBKIT.split_ascii_whitespace()
}

pub fn prefixed() -> impl Iterator<Item = &'static str> {
    ONLY_WEBKIT.split_ascii_whitespace()
}

/// Is there such a property? In lower case; custom ones always are.
pub fn is_property(name: &str) -> bool {
    static K: OnceLock<HashSet<&'static str>> = OnceLock::new();
    let k = K.get_or_init(|| longhands().chain(shorthands()).chain(prefixed()).collect());
    name.starts_with("--") || k.contains(name) || name.strip_prefix("-webkit-").is_some_and(|n| aliases().any(|a| a == n)) || matches!(name, "-moz-appearance" | "-moz-user-select" | "-moz-box-sizing")
}

/// `@supports` and `CSS.supports()`, with or without the outer brackets.
pub fn supports(condition: &str) -> bool {
    let v = css::parse_component_values(condition);
    css::eval_supports(&v) || css::eval_supports(&[Cv::Block('(', v)])
}

fn lengths(name: &str) -> Option<&'static str> {
    let one = |l: &[&str]| l.contains(&name);
    Some(if one(&["width", "height", "min-width", "min-height"]) {
        "auto min-content max-content fit-content -moz-available -webkit-fill-available stretch -moz-min-content -moz-max-content -moz-fit-content"
    } else if one(&["max-width", "max-height"]) {
        "none min-content max-content fit-content -moz-available -webkit-fill-available stretch -moz-min-content -moz-max-content -moz-fit-content"
    } else if one(&["top", "right", "bottom", "left", "margin-top", "margin-right", "margin-bottom", "margin-left"]) {
        "auto"
    } else if name.starts_with("padding-") && one(&["padding-top", "padding-right", "padding-bottom", "padding-left"]) {
        ""
    } else if one(&["border-top-width", "border-right-width", "border-bottom-width", "border-left-width", "outline-width"]) {
        "thin medium thick"
    } else if name == "font-size" {
        "xx-small x-small small medium large x-large xx-large xxx-large smaller larger math"
    } else if one(&["row-gap", "column-gap", "letter-spacing", "word-spacing"]) {
        "normal"
    } else {
        return None;
    })
}

fn keywords(name: &str) -> Option<&'static str> {
    Some(match name {
        "display" => "none block inline inline-block flex inline-flex grid inline-grid table inline-table table-row table-cell table-row-group table-header-group \
                      table-footer-group table-column table-column-group table-caption list-item contents flow-root flow ruby -webkit-box -webkit-inline-box -webkit-flex -webkit-inline-flex",
        "position" => "static relative absolute fixed sticky -webkit-sticky",
        "visibility" => "visible hidden collapse",
        "float" => "none left right inline-start inline-end",
        "overflow-x" | "overflow-y" => "visible hidden scroll auto clip overlay",
        "box-sizing" => "content-box border-box",
        "flex-direction" => "row row-reverse column column-reverse",
        "flex-wrap" => "nowrap wrap wrap-reverse",
        "pointer-events" => "auto none all fill stroke painted visible visiblefill visiblestroke visiblepainted bounding-box",
        _ => return None,
    })
}

/// Would a browser take this value? Certain only of the common properties;
/// others take what can be read at all.
pub fn is_valid(name: &str, value: &str) -> bool {
    if name.starts_with("--") {
        return true;
    }
    let v = css::parse_component_values(value);
    let words: Vec<&Cv> = v.iter().filter(|c| !c.is_ws()).collect();
    if words.is_empty() || words.iter().any(|c| matches!(c, Cv::T(Token::Semicolon) | Cv::T(Token::Delim('!')) | Cv::Block('{', _))) {
        return false;
    }
    // Known only once the variables are.
    if crate::style::contains_var(&v) {
        return true;
    }
    let first = words[0];
    let word = first.ident().map(|i| i.to_ascii_lowercase());
    let single = words.len() == 1;
    if single && word.as_deref().is_some_and(|w| matches!(w, "inherit" | "initial" | "unset" | "revert" | "revert-layer")) {
        return true;
    }
    let listed = |l: &str| word.as_deref().is_some_and(|w| l.split_ascii_whitespace().any(|k| k == w));
    if let Some(l) = lengths(name) {
        return single
            && match first {
                Cv::Func(..) => true,
                Cv::T(Token::Number(n)) => *n == 0.0,
                Cv::T(Token::Percentage(_)) => true,
                Cv::T(Token::Dimension(_, u)) => values::unit_to_px(1.0, &u.to_ascii_lowercase(), &values::LenCtx { font_size: 16.0, root_font_size: 16.0, vw: 1.0, vh: 1.0 }).is_some(),
                _ => listed(l),
            };
    }
    if let Some(l) = keywords(name) {
        return listed(l) && (single || matches!(name, "display"));
    }
    match name {
        "color" | "background-color" | "border-top-color" | "border-right-color" | "border-bottom-color" | "border-left-color" | "outline-color" => {
            single && (matches!(first, Cv::Func(..)) || values::parse_color(first).is_some())
        }
        "opacity" => single && matches!(first, Cv::T(Token::Number(_) | Token::Percentage(_)) | Cv::Func(..)),
        "z-index" => single && (matches!(first, Cv::T(Token::Number(n)) if n.fract() == 0.0) || matches!(first, Cv::Func(..)) || listed("auto")),
        "order" | "flex-grow" | "flex-shrink" => single && matches!(first, Cv::T(Token::Number(_)) | Cv::Func(..)),
        _ => true,
    }
}

/// The longhands a shorthand sets, with their values; empty for longhands.
pub fn expand(name: &str, value: &str) -> Vec<(String, String)> {
    let v = css::parse_component_values(value);
    if crate::style::contains_var(&v) || matches!(name, "animation" | "transition" | "all") {
        return Vec::new();
    }
    let mut out = Vec::new();
    crate::style::expand(name, &v, &mut out);
    if out.len() == 1 && out[0].0 == name {
        return Vec::new();
    }
    let text = |v: &[Cv]| v.iter().map(|c| c.to_string()).collect::<String>().trim().to_owned();
    out.iter().map(|(n, v)| (n.clone(), text(v))).collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn names_and_values() {
        for p in ["transform", "margin", "-webkit-transform", "-webkit-line-clamp", "--x"] {
            assert!(is_property(p), "{p}");
        }
        assert!(!is_property("foo-bar") && !is_property("-webkit-foo") && !is_property("constructor"));
        for (p, v) in [("width", "10px"), ("width", "0"), ("width", "calc(1px + 2%)"), ("width", "var(--w)"), ("display", "inline-block"), ("color", "#fff"), ("color", "rgb(1 2 3)"), ("z-index", "-1"), ("transform", "rotate(2deg)"), ("width", "inherit")] {
            assert!(is_valid(p, v), "{p}: {v}");
        }
        for (p, v) in [("width", "10"), ("width", "NaNpx"), ("width", "undefined"), ("width", "1px 2px"), ("display", "blck"), ("color", "nocolour"), ("color", "red !important"), ("z-index", "1.5"), ("transform", ""), ("left", "5zz")] {
            assert!(!is_valid(p, v), "{p}: {v}");
        }
    }

    #[test]
    fn conditions() {
        for c in ["display: grid", "(display: grid) and (not (foo: bar))", "(grid-template-columns: subgrid)", "selector(a:hover)", "(-webkit-transform: none)", "(--a: b)"] {
            assert!(supports(c), "{c}");
        }
        for c in ["foo: bar", "(backdrop-filter: blur(2px))", "(width: 5)", "", "(display: grid) and (foo: bar)"] {
            assert!(!supports(c), "{c}");
        }
    }

    #[test]
    fn shorthands_expand() {
        let e = |n: &str, v: &str| expand(n, v).into_iter().map(|(n, v)| format!("{n}:{v}")).collect::<Vec<_>>().join(";");
        assert_eq!(e("margin", "1px auto"), "margin-top:1px;margin-right:auto;margin-bottom:1px;margin-left:auto");
        assert_eq!(e("overflow", "hidden"), "overflow-x:hidden;overflow-y:hidden");
        assert_eq!(e("width", "1px"), "");
        // All of the longhands are properties.
        for s in shorthands() {
            for (n, _) in expand(s, "1px") {
                assert!(is_property(&n), "{s}: {n}");
            }
        }
    }
}
