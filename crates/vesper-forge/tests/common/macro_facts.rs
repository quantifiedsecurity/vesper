//! The macro-source facts the typed Expr tests read: the spans of macro
//! definitions, functions, parameters and invocations of small sources.
//!
//! They were recorded once from `vesper_syntax::macro_source::parse` (tag
//! `rust-compiler-final`) into `tests/golden/macro_sources.json`, so the
//! tests do not link the Rust parser (#7776). Every source a test uses must
//! be in the golden.
#![allow(dead_code)]

use serde::{Deserialize, Serialize};
use std::{collections::BTreeMap, ops::Range};
use vesper_forge::typed_quote::{FunctionId, FunctionSyntax, ParameterSyntax};

const GOLDEN: &str = include_str!("../golden/macro_sources.json");

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Param {
    pub name: String,
    pub span: [usize; 2],
    pub name_span: [usize; 2],
    pub projected: bool,
    pub pass: String,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Function {
    pub name: String,
    pub header_span: [usize; 2],
    pub body_span: [usize; 2],
    pub generic: bool,
    pub params: Vec<Param>,
    pub invocations: Vec<usize>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Definition {
    pub quote_span: [usize; 2],
    pub parameter_names: Vec<[usize; 2]>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Invocation {
    pub span: [usize; 2],
    pub arguments: Vec<[usize; 2]>,
    pub definition: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Facts {
    pub functions: Vec<Function>,
    pub definitions: Vec<Definition>,
    pub invocations: Vec<Invocation>,
}

pub fn range(span: [usize; 2]) -> Range<usize> {
    span[0]..span[1]
}

impl Facts {
    /// The recorded facts of `source`.
    pub fn load(source: &str) -> Self {
        let all: BTreeMap<String, Facts> = serde_json::from_str(GOLDEN).unwrap();
        all.get(source)
            .unwrap_or_else(|| panic!("no recorded macro-source facts for {source:?}"))
            .clone()
    }

    /// The function named `name`, and its index.
    pub fn function_named(&self, name: &str) -> (usize, &Function) {
        self.functions
            .iter()
            .enumerate()
            .find(|(_, f)| f.name == name)
            .unwrap_or_else(|| panic!("no function {name}"))
    }

    /// What `resolve_expr_function_body` takes for function `index` of `source`.
    pub fn function_syntax(&self, source: &str, index: usize) -> FunctionSyntax {
        let f = &self.functions[index];
        FunctionSyntax {
            source: source.to_owned(),
            function: FunctionId(index),
            header_span: range(f.header_span),
            body_span: range(f.body_span),
            generic: f.generic,
            parameters: f
                .params
                .iter()
                .map(|p| ParameterSyntax {
                    name: p.name.clone(),
                    span: range(p.span),
                    name_span: range(p.name_span),
                    projected: p.projected,
                })
                .collect(),
        }
    }
}
