use proc_macro2::{Span, TokenStream};
use quote::ToTokens;
use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicUsize, Ordering::Relaxed};
use syn::parse::{Error, Parse, ParseStream, Result};
use syn::punctuated::Punctuated;
use syn::{Token, braced, token};
use wit_bindgen_core::wit_parser::{PackageId, Resolve, WorldId};
use wit_bindgen_wrpc_rust::{Opts, WithOption};

#[proc_macro]
pub fn generate(input: proc_macro::TokenStream) -> proc_macro::TokenStream {
    syn::parse_macro_input!(input as Config)
        .expand()
        .unwrap_or_else(Error::into_compile_error)
        .into()
}

fn anyhow_to_syn(span: Span, err: anyhow::Error) -> Error {
    let err = attach_with_context(err);
    let mut msg = err.to_string();
    for cause in err.chain().skip(1) {
        msg.push_str(&format!("\n\nCaused by:\n  {cause}"));
    }
    Error::new(span, msg)
}

fn attach_with_context(err: anyhow::Error) -> anyhow::Error {
    if let Some(e) = err.downcast_ref::<wit_bindgen_wrpc_rust::MissingWith>() {
        let option = e.0.clone();
        return err.context(format!(
            "missing one of:\n\
            * `generate_all` option\n\
            * `with: {{ \"{option}\": path::to::bindings, }}`\n\
            * `with: {{ \"{option}\": generate, }}`\
            "
        ));
    }
    err
}

struct Config {
    opts: Opts,
    resolve: Resolve,
    world: WorldId,
    files: Vec<PathBuf>,
    debug: bool,
}

/// The source of the wit package definition
enum Source {
    /// A path to a wit directory
    Paths(Vec<PathBuf>),
    /// Inline sources have an optional path to a directory of their dependencies
    Inline(String, Option<Vec<PathBuf>>),
}

impl Parse for Config {
    fn parse(input: ParseStream<'_>) -> Result<Self> {
        let call_site = Span::call_site();
        let mut opts = Opts::default();
        let mut world = None;
        let mut source = None;
        let mut features = Vec::new();
        let mut debug = false;

        if input.peek(token::Brace) {
            let content;
            syn::braced!(content in input);
            let fields = Punctuated::<Opt, Token![,]>::parse_terminated(&content)?;
            for field in fields.into_pairs() {
                match field.into_value() {
                    Opt::Path(span, p) => {
                        let paths = p
                            .into_iter()
                            .map(|f| f.evaluate_string())
                            .collect::<Result<Vec<_>>>()?
                            .into_iter()
                            .map(PathBuf::from)
                            .collect();

                        source = Some(match source {
                            Some(Source::Paths(_) | Source::Inline(_, Some(_))) => {
                                return Err(Error::new(span, "cannot specify second source"));
                            }
                            Some(Source::Inline(i, None)) => Source::Inline(i, Some(paths)),
                            None => Source::Paths(paths),
                        });
                    }
                    Opt::World(s) => {
                        if world.is_some() {
                            return Err(Error::new(s.span(), "cannot specify second world"));
                        }
                        world = Some(s.value());
                    }
                    Opt::Inline(s) => {
                        source = Some(match source {
                            Some(Source::Inline(_, _)) => {
                                return Err(Error::new(s.span(), "cannot specify second source"));
                            }
                            Some(Source::Paths(p)) => Source::Inline(s.value(), Some(p)),
                            None => Source::Inline(s.value(), None),
                        });
                    }
                    Opt::RawStrings => opts.raw_strings = true,
                    Opt::Skip(list) => opts.skip.extend(list.iter().map(syn::LitStr::value)),
                    Opt::RuntimePath(path) => opts.runtime_path = Some(path.value()),
                    Opt::MapType(path) => opts.map_type = Some(path.value()),
                    Opt::BitflagsPath(path) => opts.bitflags_path = Some(path.value()),
                    Opt::Stubs => {
                        opts.stubs = true;
                    }
                    Opt::AdditionalDerives(paths) => {
                        opts.additional_derive_attributes = paths
                            .into_iter()
                            .map(|p| p.into_token_stream().to_string())
                            .collect();
                    }
                    Opt::AdditionalDerivesIgnore(list) => {
                        opts.additional_derive_ignore =
                            list.into_iter().map(|i| i.value()).collect()
                    }
                    Opt::AdditionalTypeAttributes(list) => opts.additional_type_attributes = list,
                    Opt::AdditionalMemberAttributes(list) => {
                        opts.additional_member_attributes = list
                    }
                    Opt::With(with) => opts.with.extend(with),
                    Opt::GenerateAll => {
                        opts.generate_all = true;
                    }
                    Opt::GenerateUnusedTypes(enable) => {
                        opts.generate_unused_types = enable.value();
                    }
                    Opt::Features(f) => {
                        features.extend(f.into_iter().map(|f| f.value()));
                    }
                    Opt::Debug(enable) => {
                        debug = enable.value();
                    }
                    Opt::MergeStructurallyEqualTypes(enable) => {
                        opts.merge_structurally_equal_types = Some(Some(enable.value()));
                    }
                    Opt::BytesPath(path) => {
                        opts.bytes_path = Some(path.value());
                    }
                    Opt::FuturesPath(path) => {
                        opts.futures_path = Some(path.value());
                    }
                    Opt::TokioUtilPath(path) => {
                        opts.tokio_util_path = Some(path.value());
                    }
                    Opt::TracingPath(path) => {
                        opts.tracing_path = Some(path.value());
                    }
                    Opt::WasmTokioPath(path) => {
                        opts.wasm_tokio_path = Some(path.value());
                    }
                    Opt::WrpcCorePath(path) => {
                        opts.wrpc_core_path = Some(path.value());
                    }
                }
            }
        } else {
            world = input.parse::<Option<syn::LitStr>>()?.map(|s| s.value());
            if input.parse::<Option<syn::token::In>>()?.is_some() {
                source = Some(Source::Paths(vec![PathBuf::from(
                    input.parse::<syn::LitStr>()?.value(),
                )]));
            }
        }
        let (resolve, main_packages, files) =
            parse_source(&source, &features).map_err(|err| anyhow_to_syn(call_site, err))?;
        let world = resolve
            .select_world(&main_packages, world.as_deref())
            .map_err(|e| anyhow_to_syn(call_site, e))?;
        Ok(Config {
            opts,
            resolve,
            world,
            files,
            debug,
        })
    }
}

/// Parse the source
fn parse_source(
    source: &Option<Source>,
    features: &[String],
) -> anyhow::Result<(Resolve, Vec<PackageId>, Vec<PathBuf>)> {
    let mut resolve = Resolve::default();
    resolve.features.extend(features.iter().cloned());
    let mut files = Vec::new();
    let mut pkgs = Vec::new();
    let root = PathBuf::from(std::env::var("CARGO_MANIFEST_DIR").unwrap());
    let mut parse = |paths: &[PathBuf]| -> anyhow::Result<()> {
        for path in paths {
            let p = root.join(path);
            // Try to normalize the path to make the error message more understandable when
            // the path is not correct. Fallback to the original path if normalization fails
            // (probably return an error somewhere else).
            let normalized_path = match std::fs::canonicalize(&p) {
                Ok(p) => p,
                Err(_) => p.clone(),
            };
            let (pkg, sources) = resolve.push_path(normalized_path)?;
            pkgs.push(pkg);
            files.extend(sources.paths().map(|p| p.to_owned()));
        }
        Ok(())
    };
    let default = root.join("wit");
    match source {
        Some(Source::Inline(s, path)) => {
            match path {
                Some(p) => parse(p)?,
                // If no `path` is explicitly specified still parse the default
                // `wit` directory if it exists. Don't require its existence,
                // however, as `inline` can be used in lieu of a folder. Test
                // whether it exists and only if there is it parsed.
                None => {
                    if default.exists() {
                        parse(&[default])?;
                    }
                }
            }
            pkgs.clear();
            pkgs.push(resolve.push_str("macro-input", s)?);
        }
        Some(Source::Paths(p)) => parse(p)?,
        None => parse(&[default])?,
    };

    Ok((resolve, pkgs, files))
}

impl Config {
    fn expand(mut self) -> Result<TokenStream> {
        let mut files = Default::default();
        let mut generator = self.opts.build();
        generator
            .generate(&mut self.resolve, self.world, &mut files)
            .map_err(|e| anyhow_to_syn(Span::call_site(), e))?;
        let (_, src) = files.iter().next().unwrap();
        let mut src = std::str::from_utf8(src).unwrap().to_string();

        // If a magical `WIT_BINDGEN_DEBUG` environment variable is set then
        // place a formatted version of the expanded code into a file. This file
        // will then show up in rustc error messages for any codegen issues and can
        // be inspected manually.
        if std::env::var("WIT_BINDGEN_DEBUG").is_ok() || self.debug {
            static INVOCATION: AtomicUsize = AtomicUsize::new(0);
            let root = Path::new(env!("DEBUG_OUTPUT_DIR"));
            let world_name = &self.resolve.worlds[self.world].name;
            let n = INVOCATION.fetch_add(1, Relaxed);
            let path = root.join(format!("{world_name}{n}.rs"));

            // optimistically format the code but don't require success
            let contents = match fmt(&src) {
                Ok(formatted) => formatted,
                Err(_) => src.clone(),
            };
            std::fs::write(&path, contents.as_bytes()).unwrap();

            src = format!("include!({path:?});");
        }
        let mut contents = src.parse::<TokenStream>().unwrap();

        // Include a dummy `include_bytes!` for any files we read so rustc knows that
        // we depend on the contents of those files.
        for file in &self.files {
            contents.extend(
                format!(
                    "const _: &[u8] = include_bytes!(r#\"{}\"#);\n",
                    file.display()
                )
                .parse::<TokenStream>()
                .unwrap(),
            );
        }

        Ok(contents)
    }
}

mod kw {
    syn::custom_keyword!(raw_strings);
    syn::custom_keyword!(skip);
    syn::custom_keyword!(world);
    syn::custom_keyword!(path);
    syn::custom_keyword!(inline);
    syn::custom_keyword!(runtime_path);
    syn::custom_keyword!(map_type);
    syn::custom_keyword!(bitflags_path);
    syn::custom_keyword!(exports);
    syn::custom_keyword!(stubs);
    syn::custom_keyword!(additional_derives);
    syn::custom_keyword!(additional_derives_ignore);
    syn::custom_keyword!(additional_type_attributes);
    syn::custom_keyword!(additional_member_attributes);
    syn::custom_keyword!(with);
    syn::custom_keyword!(generate_all);
    syn::custom_keyword!(generate_unused_types);
    syn::custom_keyword!(features);
    syn::custom_keyword!(debug);
    syn::custom_keyword!(merge_structurally_equal_types);
    syn::custom_keyword!(bytes_path);
    syn::custom_keyword!(futures_path);
    syn::custom_keyword!(tokio_util_path);
    syn::custom_keyword!(tracing_path);
    syn::custom_keyword!(wasm_tokio_path);
    syn::custom_keyword!(wrpc_core_path);
}

#[cfg(feature = "macro-string")]
type PathType = macro_string::MacroString;
#[cfg(not(feature = "macro-string"))]
type PathType = syn::LitStr;

trait EvaluateString {
    fn evaluate_string(&self) -> Result<String>;
}

#[cfg(feature = "macro-string")]
impl EvaluateString for macro_string::MacroString {
    fn evaluate_string(&self) -> Result<String> {
        self.eval()
    }
}

#[cfg(not(feature = "macro-string"))]
impl EvaluateString for syn::LitStr {
    fn evaluate_string(&self) -> Result<String> {
        Ok(self.value())
    }
}

enum Opt {
    World(syn::LitStr),
    Path(Span, Vec<PathType>),
    Inline(syn::LitStr),
    RawStrings,
    Skip(Vec<syn::LitStr>),
    RuntimePath(syn::LitStr),
    MapType(syn::LitStr),
    BitflagsPath(syn::LitStr),
    Stubs,
    // Parse as paths so we can take the concrete types/macro names rather than raw strings
    AdditionalDerives(Vec<syn::Path>),
    AdditionalDerivesIgnore(Vec<syn::LitStr>),
    AdditionalTypeAttributes(Vec<(String, String)>),
    AdditionalMemberAttributes(Vec<(String, String)>),
    With(HashMap<String, WithOption>),
    GenerateAll,
    GenerateUnusedTypes(syn::LitBool),
    Features(Vec<syn::LitStr>),
    Debug(syn::LitBool),
    MergeStructurallyEqualTypes(syn::LitBool),
    BytesPath(syn::LitStr),
    FuturesPath(syn::LitStr),
    TokioUtilPath(syn::LitStr),
    TracingPath(syn::LitStr),
    WasmTokioPath(syn::LitStr),
    WrpcCorePath(syn::LitStr),
}

impl Parse for Opt {
    fn parse(input: ParseStream<'_>) -> Result<Self> {
        let l = input.lookahead1();
        if l.peek(kw::path) {
            input.parse::<kw::path>()?;
            input.parse::<Token![:]>()?;
            // the `path` supports two forms:
            // * path: "xxx"
            // * path: ["aaa", "bbb"]
            if input.peek(token::Bracket) {
                let contents;
                syn::bracketed!(contents in input);
                let span = input.span();
                let list = Punctuated::<PathType, Token![,]>::parse_terminated(&contents)?;
                Ok(Opt::Path(span, list.into_iter().collect()))
            } else {
                let span = input.span();
                let path: PathType = input.parse()?;
                Ok(Opt::Path(span, vec![path]))
            }
        } else if l.peek(kw::inline) {
            input.parse::<kw::inline>()?;
            input.parse::<Token![:]>()?;
            Ok(Opt::Inline(input.parse()?))
        } else if l.peek(kw::world) {
            input.parse::<kw::world>()?;
            input.parse::<Token![:]>()?;
            Ok(Opt::World(input.parse()?))
        } else if l.peek(kw::raw_strings) {
            input.parse::<kw::raw_strings>()?;
            Ok(Opt::RawStrings)
        } else if l.peek(kw::skip) {
            input.parse::<kw::skip>()?;
            input.parse::<Token![:]>()?;
            let contents;
            syn::bracketed!(contents in input);
            let list = Punctuated::<_, Token![,]>::parse_terminated(&contents)?;
            Ok(Opt::Skip(list.iter().cloned().collect()))
        } else if l.peek(kw::runtime_path) {
            input.parse::<kw::runtime_path>()?;
            input.parse::<Token![:]>()?;
            Ok(Opt::RuntimePath(input.parse()?))
        } else if l.peek(kw::map_type) {
            input.parse::<kw::map_type>()?;
            input.parse::<Token![:]>()?;
            Ok(Opt::MapType(input.parse()?))
        } else if l.peek(kw::bitflags_path) {
            input.parse::<kw::bitflags_path>()?;
            input.parse::<Token![:]>()?;
            Ok(Opt::BitflagsPath(input.parse()?))
        } else if l.peek(kw::stubs) {
            input.parse::<kw::stubs>()?;
            Ok(Opt::Stubs)
        } else if l.peek(kw::additional_derives) {
            input.parse::<kw::additional_derives>()?;
            input.parse::<Token![:]>()?;
            let contents;
            syn::bracketed!(contents in input);
            let list = Punctuated::<_, Token![,]>::parse_terminated(&contents)?;
            Ok(Opt::AdditionalDerives(list.iter().cloned().collect()))
        } else if l.peek(kw::additional_derives_ignore) {
            input.parse::<kw::additional_derives_ignore>()?;
            input.parse::<Token![:]>()?;
            let contents;
            syn::bracketed!(contents in input);
            let list = Punctuated::<_, Token![,]>::parse_terminated(&contents)?;
            Ok(Opt::AdditionalDerivesIgnore(list.iter().cloned().collect()))
        } else if l.peek(kw::additional_type_attributes) {
            input.parse::<kw::additional_type_attributes>()?;
            input.parse::<Token![:]>()?;
            let contents;
            braced!(contents in input);
            let fields: Punctuated<_, Token![,]> =
                contents.parse_terminated(attr_map_field_parse, Token![,])?;
            Ok(Opt::AdditionalTypeAttributes(
                fields.into_iter().flatten().collect(),
            ))
        } else if l.peek(kw::additional_member_attributes) {
            input.parse::<kw::additional_member_attributes>()?;
            input.parse::<Token![:]>()?;
            let contents;
            braced!(contents in input);
            let fields: Punctuated<_, Token![,]> =
                contents.parse_terminated(attr_map_field_parse, Token![,])?;
            Ok(Opt::AdditionalMemberAttributes(
                fields.into_iter().flatten().collect(),
            ))
        } else if l.peek(kw::with) {
            input.parse::<kw::with>()?;
            input.parse::<Token![:]>()?;
            let contents;
            let _lbrace = braced!(contents in input);
            let fields: Punctuated<_, Token![,]> =
                contents.parse_terminated(with_field_parse, Token![,])?;
            Ok(Opt::With(HashMap::from_iter(fields)))
        } else if l.peek(kw::generate_all) {
            input.parse::<kw::generate_all>()?;
            Ok(Opt::GenerateAll)
        } else if l.peek(kw::generate_unused_types) {
            input.parse::<kw::generate_unused_types>()?;
            input.parse::<Token![:]>()?;
            Ok(Opt::GenerateUnusedTypes(input.parse()?))
        } else if l.peek(kw::features) {
            input.parse::<kw::features>()?;
            input.parse::<Token![:]>()?;
            let contents;
            syn::bracketed!(contents in input);
            let list = Punctuated::<_, Token![,]>::parse_terminated(&contents)?;
            Ok(Opt::Features(list.into_iter().collect()))
        } else if l.peek(kw::debug) {
            input.parse::<kw::debug>()?;
            input.parse::<Token![:]>()?;
            Ok(Opt::Debug(input.parse()?))
        } else if l.peek(kw::merge_structurally_equal_types) {
            input.parse::<kw::merge_structurally_equal_types>()?;
            input.parse::<Token![:]>()?;
            Ok(Opt::MergeStructurallyEqualTypes(input.parse()?))
        } else if l.peek(kw::bytes_path) {
            input.parse::<kw::bytes_path>()?;
            input.parse::<Token![:]>()?;
            Ok(Opt::BytesPath(input.parse()?))
        } else if l.peek(kw::futures_path) {
            input.parse::<kw::futures_path>()?;
            input.parse::<Token![:]>()?;
            Ok(Opt::FuturesPath(input.parse()?))
        } else if l.peek(kw::tokio_util_path) {
            input.parse::<kw::tokio_util_path>()?;
            input.parse::<Token![:]>()?;
            Ok(Opt::TokioUtilPath(input.parse()?))
        } else if l.peek(kw::tracing_path) {
            input.parse::<kw::tracing_path>()?;
            input.parse::<Token![:]>()?;
            Ok(Opt::TracingPath(input.parse()?))
        } else if l.peek(kw::wasm_tokio_path) {
            input.parse::<kw::wasm_tokio_path>()?;
            input.parse::<Token![:]>()?;
            Ok(Opt::WasmTokioPath(input.parse()?))
        } else if l.peek(kw::wrpc_core_path) {
            input.parse::<kw::wrpc_core_path>()?;
            input.parse::<Token![:]>()?;
            Ok(Opt::WrpcCorePath(input.parse()?))
        } else {
            Err(l.error())
        }
    }
}

// Parse one `"selector": [#[attr] ...]` entry into a pair per attribute.
fn attr_map_field_parse(input: ParseStream<'_>) -> Result<Vec<(String, String)>> {
    let selector = input.parse::<syn::LitStr>()?;
    input.parse::<Token![:]>()?;
    let contents;
    let bracket = syn::bracketed!(contents in input);
    let attrs = contents.call(syn::Attribute::parse_outer)?;
    if !contents.is_empty() {
        return Err(contents.error("expected an outer attribute, `#[...]`"));
    }
    // An empty list would flatten away and escape the unused-selector check.
    if attrs.is_empty() {
        return Err(Error::new(
            bracket.span.join(),
            "attribute list must not be empty",
        ));
    }
    let selector = selector.value();
    Ok(attrs
        .into_iter()
        .map(|a| (selector.clone(), a.to_token_stream().to_string()))
        .collect())
}

fn with_field_parse(input: ParseStream<'_>) -> Result<(String, WithOption)> {
    let interface = input.parse::<syn::LitStr>()?.value();
    input.parse::<Token![:]>()?;
    let start = input.span();
    let path = input.parse::<syn::Path>()?;

    // It's not possible for the segments of a path to be empty
    let span = start
        .join(path.segments.last().unwrap().ident.span())
        .unwrap_or(start);

    if path.is_ident("generate") {
        return Ok((interface, WithOption::Generate));
    }

    let mut buf = String::new();
    let append = |buf: &mut String, segment: syn::PathSegment| -> Result<()> {
        if !segment.arguments.is_none() {
            return Err(Error::new(
                span,
                "Module path must not contain angles or parens",
            ));
        }

        buf.push_str(&segment.ident.to_string());

        Ok(())
    };

    if path.leading_colon.is_some() {
        buf.push_str("::");
    }

    let mut segments = path.segments.into_iter();

    if let Some(segment) = segments.next() {
        append(&mut buf, segment)?;
    }

    for segment in segments {
        buf.push_str("::");
        append(&mut buf, segment)?;
    }

    Ok((interface, WithOption::Path(buf)))
}

/// Format a valid Rust string
fn fmt(input: &str) -> Result<String> {
    let syntax_tree = syn::parse_file(input)?;
    Ok(prettyplease::unparse(&syntax_tree))
}
