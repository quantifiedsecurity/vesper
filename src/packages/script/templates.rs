//! Portable Place IR for native package exports. The wire format carries
//! only source-independent operations on copy values and no span-keyed facts.

use crate::{
    ast::{Effects, Function, Generic, Literal, Mode, Pass, Pattern, PatternKind, Type},
    check::World,
    ir::{self, Block, FunctionIr, Instruction, Op, Program, Terminator, ValueId},
};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, BTreeSet};

const ABI_PREFIX: &[u8] = b"VPTI\x01";
const MAX_TEMPLATE_OPS: usize = 32;
// Bound the extra lowering work before inspecting the actual Place IR size.
const MAX_TEMPLATE_SOURCE_BYTES: usize = 4096;
const DECODE_DEPTH: usize = 16;

/// A package's reusable native bodies, decoded before caller code generation.
#[derive(Default, Serialize, Deserialize)]
#[serde(transparent)]
pub struct NativeTemplates(BTreeMap<String, Template>);

#[derive(Serialize, Deserialize)]
struct Template {
    generics: Vec<Generic>,
    params: Vec<(String, Pass, Type)>,
    result: Type,
    ops: Vec<Step>,
    output: ValueId,
}

#[derive(Serialize, Deserialize)]
struct Step {
    ty: Type,
    op: TemplateOp,
}

#[derive(Serialize, Deserialize)]
enum TemplateOp {
    Unit,
    Int(i128),
    Bool(bool),
    Read(String, Pass),
    Bind(String, ValueId),
    Wrapping(String, ValueId, ValueId),
}

fn copy_type(ty: &Type, generics: &[Generic]) -> bool {
    super::scalar(ty)
        || *ty == Type::unit()
        || matches!(ty, Type::Named(name, args) if args.is_empty()
            && generics.iter().any(|generic| generic.name == *name))
}

pub(super) fn eligible_signature(function: &Function) -> bool {
    let generics = &function.generics;
    !function.fip
        && function.effects == Effects::default()
        && generics.iter().all(|g| !g.row && g.bound == Mode::Copy)
        && copy_type(&function.result, generics)
        && function.params.iter().all(|param| {
            param.pass != Pass::Inout
                && param.projections.is_empty()
                && param.projection_passes.is_empty()
                && copy_type(&param.ty, generics)
        })
}

fn params(function: &Function) -> impl Iterator<Item = (&str, Pass, &Type)> {
    function
        .params
        .iter()
        .map(|p| (p.name.as_str(), p.pass, &p.ty))
}

impl NativeTemplates {
    pub(super) fn capture(
        world: &World,
        public: &BTreeSet<String>,
        generics: &BTreeSet<String>,
    ) -> Result<Self, String> {
        let functions: Vec<_> = public
            .iter()
            .chain(generics)
            .filter_map(|name| world.functions.get(name))
            .filter(|f| {
                eligible_signature(f)
                    && f.body
                        .as_ref()
                        .is_some_and(|body| body.span.len() <= MAX_TEMPLATE_SOURCE_BYTES)
            })
            .collect();
        let program = ir::lower_functions(world, functions.iter().copied());
        let templates = functions
            .into_iter()
            .filter_map(|f| {
                let template = Template::capture(f, program.functions.get(&f.name)?)?;
                template.lower(f)?;
                Some((f.name.clone(), template))
            })
            .collect::<BTreeMap<_, _>>();
        if generics.iter().any(|name| !templates.contains_key(name)) {
            return Err("generic export is outside the native Place IR template ABI".into());
        }
        Ok(Self(templates))
    }

    /// Return a versioned section only when this package exports templates.
    pub fn encode(&self) -> Result<Vec<u8>, String> {
        if self.0.is_empty() {
            return Ok(Vec::new());
        }
        let mut bytes = ABI_PREFIX.to_vec();
        ciborium::into_writer(self, &mut bytes).map_err(|error| error.to_string())?;
        Ok(bytes)
    }

    /// Read one template section without accepting an unknown ABI, trailing
    /// data or duplicate export names across packages.
    pub fn add_section(&mut self, bytes: &[u8]) -> Result<(), String> {
        let mut input = bytes
            .strip_prefix(ABI_PREFIX)
            .ok_or("unsupported native Place IR template ABI")?;
        let decoded: Self =
            ciborium::de::from_reader_with_recursion_limit(&mut input, DECODE_DEPTH)
                .map_err(|error| error.to_string())?;
        if !input.is_empty()
            || decoded.0.is_empty()
            || decoded.encode()? != bytes
            || decoded.0.keys().any(|name| self.0.contains_key(name))
        {
            return Err("invalid native Place IR template section".into());
        }
        self.0.extend(decoded.0);
        Ok(())
    }

    pub(crate) fn install(&self, world: &World, program: &mut Program) -> Result<(), String> {
        let mut imported = Program::default();
        for (name, template) in &self.0 {
            let body = world
                .functions
                .get(name)
                .filter(|declaration| declaration.body.is_none())
                .and_then(|declaration| template.lower(declaration))
                .ok_or_else(|| format!("invalid Place IR template for '{name}'"))?;
            imported.functions.insert(name.clone(), body);
        }
        ir::thread_tokens(&mut imported);
        program.functions.extend(imported.functions);
        Ok(())
    }
}

impl Template {
    fn capture(function: &Function, body: &FunctionIr) -> Option<Self> {
        let [block] = body.blocks.as_slice() else {
            return None;
        };
        let Terminator::Return(output) = block.terminator else {
            return None;
        };
        if !block.params.is_empty() || !within_budget(block.instructions.len()) {
            return None;
        }
        let mut ops = Vec::with_capacity(block.instructions.len());
        for instruction in &block.instructions {
            if instruction.fallible || instruction.dest as usize != ops.len() {
                return None;
            }
            let op = match &instruction.op {
                Op::Unit => TemplateOp::Unit,
                Op::Constant(Literal::Int(value)) => TemplateOp::Int(*value),
                Op::Constant(Literal::Bool(value)) => TemplateOp::Bool(*value),
                Op::Read {
                    root,
                    path,
                    pass,
                    projections,
                } if path.is_empty() && projections.is_empty() => {
                    TemplateOp::Read(root.clone(), *pass)
                }
                Op::Bind { pattern, value } => {
                    let PatternKind::Bind(name) = &pattern.kind else {
                        return None;
                    };
                    TemplateOp::Bind(name.clone(), *value)
                }
                Op::Binary(op, a, b) if crate::numeric::wrapping_intrinsic(op).is_some() => {
                    TemplateOp::Wrapping(op.clone(), *a, *b)
                }
                _ => return None,
            };
            ops.push(Step {
                ty: instruction.ty.clone(),
                op,
            });
        }
        Some(Self {
            generics: function.generics.clone(),
            params: params(function)
                .map(|(n, p, t)| (n.into(), p, t.clone()))
                .collect(),
            result: function.result.clone(),
            ops,
            output,
        })
    }

    /// Validate the ABI and every local/value reference before constructing IR.
    fn lower(&self, function: &Function) -> Option<FunctionIr> {
        if !eligible_signature(function)
            || self.generics != function.generics
            || self.result != function.result
            || !self
                .params
                .iter()
                .map(|(n, p, t)| (n.as_str(), *p, t))
                .eq(params(function))
            || !within_budget(self.ops.len())
        {
            return None;
        }
        let mut locals: BTreeMap<_, _> = function
            .params
            .iter()
            .map(|p| (p.name.clone(), p.ty.clone()))
            .collect();
        let mut values = BTreeMap::new();
        let mut instructions = Vec::with_capacity(self.ops.len());
        for (dest, step) in self.ops.iter().enumerate() {
            let ty = &step.ty;
            if !copy_type(ty, &self.generics) {
                return None;
            }
            let op = match &step.op {
                TemplateOp::Unit if *ty == Type::unit() => Op::Unit,
                TemplateOp::Int(n) if integer_literal(*n, ty) => Op::Constant(Literal::Int(*n)),
                TemplateOp::Bool(b) if *ty == Type::named("bool") => {
                    Op::Constant(Literal::Bool(*b))
                }
                TemplateOp::Read(root, pass)
                    if *pass != Pass::Inout && locals.get(root) == Some(ty) =>
                {
                    Op::Read {
                        root: root.clone(),
                        path: Vec::new(),
                        pass: *pass,
                        projections: Vec::new(),
                    }
                }
                TemplateOp::Bind(name, value)
                    if *ty == Type::unit() && !locals.contains_key(name) =>
                {
                    locals.insert(name.clone(), values.get(value).cloned()?);
                    Op::Bind {
                        pattern: Pattern {
                            kind: PatternKind::Bind(name.clone()),
                            span: 0..0,
                            integer_kind: None,
                            float_kind: None,
                        },
                        value: *value,
                    }
                }
                TemplateOp::Wrapping(op, a, b)
                    if crate::numeric::wrapping_intrinsic(op).is_some()
                        && crate::numeric::IntegerKind::from_type(ty)
                            .is_some_and(|kind| !kind.wide())
                        && values.get(a) == Some(ty)
                        && values.get(b) == Some(ty) =>
                {
                    Op::Binary(op.clone(), *a, *b)
                }
                _ => return None,
            };
            let dest = dest as ValueId;
            values.insert(dest, ty.clone());
            instructions.push(Instruction {
                dest,
                op,
                ty: ty.clone(),
                span: 0..0,
                token: None,
                fallible: false,
            });
        }
        if values.get(&self.output) != Some(&self.result) {
            return None;
        }
        Some(FunctionIr {
            fission: Default::default(),
            name: function.name.clone(),
            params: function.params.clone(),
            result: self.result.clone(),
            effects: Effects::default(),
            bounds: self
                .generics
                .iter()
                .map(|g| (g.name.clone(), g.bound))
                .collect(),
            external_captures: BTreeSet::new(),
            blocks: vec![Block {
                entry_token: 0,
                outgoing_token: 0,
                incoming_tokens: Vec::new(),
                params: Vec::new(),
                instructions,
                terminator: Terminator::Return(self.output),
            }],
            values,
            locals,
            fip_call_slots: BTreeMap::new(),
            fip_join_slots: BTreeMap::new(),
            box_drops_before_inst: BTreeMap::new(),
            box_drops_after_inst: BTreeMap::new(),
            box_drops_before_term: BTreeMap::new(),
        })
    }
}

fn integer_literal(n: i128, ty: &Type) -> bool {
    crate::numeric::IntegerKind::from_type(ty)
        .is_some_and(|kind| !kind.wide() && (kind.min()..=kind.max()).contains(&n))
}

fn within_budget(instructions: usize) -> bool {
    // The single return terminator uses one op in the budget.
    instructions < MAX_TEMPLATE_OPS
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wire_version_contract_and_references_are_validated() {
        let module = crate::parser::parse("fn id[T: mod copy](x: T) -> T { x }").module;
        let checked = crate::check::check(&module);
        assert!(checked.diagnostics.is_empty(), "{:?}", checked.diagnostics);
        let mut world = checked.world;
        let name = String::from("id");
        let mut producer =
            NativeTemplates::capture(&world, &BTreeSet::new(), &BTreeSet::from([name.clone()]))
                .unwrap();
        world.functions.get_mut(&name).unwrap().body = None;
        let bytes = producer.encode().unwrap();
        let mut consumer = NativeTemplates::default();
        let mut unknown = bytes.clone();
        unknown[ABI_PREFIX.len() - 1] += 1;
        assert!(consumer.add_section(&unknown).is_err());
        let mut trailing = bytes.clone();
        trailing.push(0);
        assert!(consumer.add_section(&trailing).is_err());
        consumer.add_section(&bytes).unwrap();
        assert!(consumer.add_section(&bytes).is_err());
        let mut program = Program::default();
        consumer.install(&world, &mut program).unwrap();
        assert_eq!(program.functions.len(), 1);

        let mut other = world.clone();
        other.functions.get_mut(&name).unwrap().params[0].pass = Pass::Sink;
        assert!(consumer.install(&other, &mut Program::default()).is_err());

        let template = producer.0.get_mut(&name).unwrap();
        template.ops[0].op = TemplateOp::Bind("other".into(), 1);
        let mut invalid = NativeTemplates::default();
        invalid.add_section(&producer.encode().unwrap()).unwrap();
        assert!(invalid.install(&world, &mut Program::default()).is_err());
    }
}
