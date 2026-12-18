//! The hygiene host: owner of every scope, expansion, splice and symbol.

use std::collections::{BTreeMap, HashMap};

use serde::{Deserialize, Serialize};

#[cfg(any(test, not(vesper_port)))]
use crate::error::SpliceFault;
use crate::error::{ForgeError, IdentityKind};
use crate::identity::{
    BinderId, Counter, ExpansionId, IdentityLimits, ScopeId, ScopeSet, SessionId, SpliceHandle,
    Symbol,
};
use crate::lex::lex_generated;
use crate::registry::{DefId, DefKind, DefinitionRegistry, PackageId};
#[cfg(not(vesper_port))]
use crate::token::TokenKind;
use crate::token::{GeneratedToken, HostToken, Origin, Quotation, QuoteItem, QuoteLimits};

/// Where a macro was invoked.
#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
pub enum InvocationSite {
    /// Directly in host-lexed source of a package.
    Source(PackageId),
    /// Inside the (finished) output of another expansion.
    Expansion(ExpansionId),
}

/// Host record of one expansion; carried into resolution and audit output.
#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct ExpansionRecord {
    pub id: ExpansionId,
    pub macro_def: DefId,
    pub macro_package: PackageId,
    pub site: InvocationSite,
    /// Package whose source contains the outermost invocation; its
    /// capability ceiling bounds the whole expansion chain.
    pub root_caller: PackageId,
    /// Fresh introduction scope for tokens this expansion generates.
    pub intro_scope: ScopeId,
}

/// What a caller of [`HygieneHost::begin_expansion`] receives.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Expansion {
    pub id: ExpansionId,
    /// One handle per caller argument, in order.
    pub splices: Vec<SpliceHandle>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum ExpansionStatus {
    Open,
    Finished,
    Failed,
}

#[derive(Clone, Debug)]
struct ExpansionState {
    record: ExpansionRecord,
    arena: BTreeMap<u32, Vec<HostToken>>,
    status: ExpansionStatus,
    typed_alive: Option<std::sync::Arc<std::sync::atomic::AtomicBool>>,
}

#[derive(Clone, Debug)]
pub(crate) struct GlobalBinding {
    pub(crate) symbol: Symbol,
    pub(crate) scopes: ScopeSet,
    pub(crate) def: DefId,
}

/// Owner of all hygiene identities for one compilation session.
///
/// Deliberately not `Clone`: two copies would share a session and counter
/// positions and could mint the same identity with different meanings.
#[derive(Debug)]
pub struct HygieneHost {
    pub(crate) typed_owner: std::sync::Arc<()>,
    session: SessionId,
    pub(crate) registry: DefinitionRegistry,
    pub(crate) quote_limits: QuoteLimits,
    scopes: Counter,
    expansions: Counter,
    splices: Counter,
    binders: Counter,
    symbol_limit: u32,
    symbols: Vec<String>,
    symbol_index: HashMap<String, Symbol>,
    module_scopes: BTreeMap<PackageId, ScopeId>,
    pub(crate) globals: Vec<GlobalBinding>,
    expansion_state: BTreeMap<u32, ExpansionState>,
    /// The Vesper resolver's copy of the globals, their definitions and the
    /// registry's packages, rebuilt when a global is declared.
    #[cfg(vesper_port)]
    pub(crate) port_tables: Option<crate::port::HostTables>,
}

impl HygieneHost {
    pub fn new(session: SessionId, registry: DefinitionRegistry) -> Self {
        Self::with_limits(
            session,
            registry,
            IdentityLimits::default(),
            QuoteLimits::default(),
        )
    }

    pub fn with_limits(
        session: SessionId,
        registry: DefinitionRegistry,
        ids: IdentityLimits,
        quote_limits: QuoteLimits,
    ) -> Self {
        Self {
            typed_owner: std::sync::Arc::new(()),
            session,
            registry,
            quote_limits,
            scopes: Counter::new(IdentityKind::Scope, ids.max_scopes),
            expansions: Counter::new(IdentityKind::Expansion, ids.max_expansions),
            splices: Counter::new(IdentityKind::Splice, ids.max_splices),
            binders: Counter::new(IdentityKind::Binder, ids.max_binders),
            symbol_limit: ids.max_symbols,
            symbols: Vec::new(),
            symbol_index: HashMap::new(),
            module_scopes: BTreeMap::new(),
            globals: Vec::new(),
            expansion_state: BTreeMap::new(),
            #[cfg(vesper_port)]
            port_tables: None,
        }
    }

    pub fn session(&self) -> SessionId {
        self.session
    }

    pub fn registry(&self) -> &DefinitionRegistry {
        &self.registry
    }

    // ----- identities ---------------------------------------------------

    /// Mints a fresh scope that has never been returned before.
    pub fn fresh_scope(&mut self) -> Result<ScopeId, ForgeError> {
        Ok(ScopeId {
            session: self.session,
            index: self.scopes.mint()?,
        })
    }

    pub(crate) fn fresh_binder(&mut self) -> Result<BinderId, ForgeError> {
        Ok(BinderId(self.binders.mint()?))
    }

    #[cfg_attr(not(vesper_port), allow(dead_code))]
    pub(crate) fn scope_counter(&self) -> (u32, u32) {
        self.scopes.state()
    }

    #[cfg_attr(not(vesper_port), allow(dead_code))]
    pub(crate) fn binder_counter(&self) -> (u32, u32) {
        self.binders.state()
    }

    /// Interns `text`.
    pub fn intern(&mut self, text: &str) -> Result<Symbol, ForgeError> {
        if let Some(&s) = self.symbol_index.get(text) {
            return Ok(s);
        }
        let n = u32::try_from(self.symbols.len()).unwrap_or(u32::MAX);
        #[cfg(vesper_port)]
        let minted = crate::port::counter_mint(n, self.symbol_limit);
        #[cfg(not(vesper_port))]
        let minted = (n < self.symbol_limit).then_some(n);
        let Some(sym_idx) = minted else {
            return Err(ForgeError::IdentityExhausted {
                kind: IdentityKind::Symbol,
                limit: self.symbol_limit,
            });
        };
        let s = Symbol(sym_idx);
        self.symbols.push(text.to_owned());
        self.symbol_index.insert(text.to_owned(), s);
        Ok(s)
    }

    /// Text of an interned symbol. Unknown symbols (forged by
    /// deserialization) print as `<?sym N>`; [`Self::validate_token`]
    /// rejects them before resolution.
    pub fn text(&self, s: Symbol) -> &str {
        self.symbols
            .get(s.0 as usize)
            .map(String::as_str)
            .unwrap_or("<?sym>")
    }

    /// The definition-site scope of `package`'s top-level environment.
    pub fn module_scope(&mut self, package: PackageId) -> Result<ScopeId, ForgeError> {
        #[cfg(vesper_port)]
        crate::port::host_check_package_known(package, self.registry.package(package).is_some())?;
        #[cfg(not(vesper_port))]
        if self.registry.package(package).is_none() {
            return Err(ForgeError::UnknownPackage(package));
        }
        if let Some(&s) = self.module_scopes.get(&package) {
            return Ok(s);
        }
        let s = self.fresh_scope()?;
        self.module_scopes.insert(package, s);
        Ok(s)
    }

    /// Checks that a scope was minted by this host.
    #[cfg(vesper_port)]
    pub fn validate_scope(&self, s: ScopeId) -> Result<(), ForgeError> {
        crate::port::host_validate_scope(s, self.session, self.scopes.next_value())
    }

    /// Checks that a scope was minted by this host.
    #[cfg(not(vesper_port))]
    pub fn validate_scope(&self, s: ScopeId) -> Result<(), ForgeError> {
        self.validate_scope_rust(s)
    }

    #[cfg(any(test, not(vesper_port)))]
    fn validate_scope_rust(&self, s: ScopeId) -> Result<(), ForgeError> {
        if s.session != self.session {
            return Err(ForgeError::ForeignScope(s));
        }
        if !self.scopes.minted(s.index) {
            return Err(ForgeError::ForgedScope(s));
        }
        Ok(())
    }

    /// Checks every host-owned identity carried by a token.
    #[cfg(vesper_port)]
    pub fn validate_token(&self, t: &HostToken) -> Result<(), ForgeError> {
        for s in t.scopes.iter() {
            self.validate_scope(s)?;
        }
        let (pkg_known, exp_status) = match t.origin {
            Origin::Source { package } => (self.registry.package(package).is_some(), 0),
            Origin::Expansion(x) => {
                let status = match self.expansion_state.get(&x.index) {
                    None => crate::port::EXP_STATUS_MISSING,
                    Some(st) => match st.status {
                        ExpansionStatus::Open => crate::port::EXP_STATUS_OPEN,
                        ExpansionStatus::Finished => crate::port::EXP_STATUS_FINISHED,
                        ExpansionStatus::Failed => crate::port::EXP_STATUS_FAILED,
                    },
                };
                (false, status)
            }
        };
        crate::port::host_validate_token_tail(
            t,
            self.symbols.len(),
            pkg_known,
            self.session,
            exp_status,
        )
    }

    /// Checks every host-owned identity carried by a token.
    #[cfg(not(vesper_port))]
    pub fn validate_token(&self, t: &HostToken) -> Result<(), ForgeError> {
        self.validate_token_rust(t)
    }

    #[cfg(any(test, not(vesper_port)))]
    fn validate_token_rust(&self, t: &HostToken) -> Result<(), ForgeError> {
        for s in t.scopes.iter() {
            self.validate_scope_rust(s)?;
        }
        if t.text.0 as usize >= self.symbols.len() {
            return Err(ForgeError::ForgedSymbol(t.text.0));
        }
        match t.origin {
            Origin::Source { package } => {
                if self.registry.package(package).is_none() {
                    return Err(ForgeError::UnknownPackage(package));
                }
            }
            Origin::Expansion(x) => {
                let st = self.state(x)?;
                if st.status != ExpansionStatus::Finished {
                    return Err(ForgeError::ExpansionNotFinished(x));
                }
            }
        }
        Ok(())
    }

    #[cfg(vesper_port)]
    fn state(&self, x: ExpansionId) -> Result<&ExpansionState, ForgeError> {
        crate::port::host_check_expansion_exists(
            x,
            self.session,
            self.expansion_state.contains_key(&x.index),
        )?;
        Ok(&self.expansion_state[&x.index])
    }

    #[cfg(not(vesper_port))]
    fn state(&self, x: ExpansionId) -> Result<&ExpansionState, ForgeError> {
        self.state_rust(x)
    }

    #[cfg(any(test, not(vesper_port)))]
    fn state_rust(&self, x: ExpansionId) -> Result<&ExpansionState, ForgeError> {
        if x.session != self.session {
            return Err(ForgeError::ForeignExpansion(x));
        }
        self.expansion_state
            .get(&x.index)
            .ok_or(ForgeError::UnknownExpansion(x))
    }

    pub fn expansion(&self, x: ExpansionId) -> Result<&ExpansionRecord, ForgeError> {
        Ok(&self.state(x)?.record)
    }

    /// Package that emitted tokens of origin `o`: the source package, or the
    /// macro package for generated tokens.
    #[cfg(vesper_port)]
    pub fn emitting_package(&self, o: Origin) -> Result<PackageId, ForgeError> {
        let (is_exp, src_pkg, exp_pkg) = match o {
            Origin::Source { package } => (false, package.0, 0),
            Origin::Expansion(x) => (true, 0, self.expansion(x)?.macro_package.0),
        };
        Ok(crate::port::host_emitting_package(is_exp, src_pkg, exp_pkg))
    }

    /// Package that emitted tokens of origin `o`: the source package, or the
    /// macro package for generated tokens.
    #[cfg(not(vesper_port))]
    pub fn emitting_package(&self, o: Origin) -> Result<PackageId, ForgeError> {
        self.emitting_package_rust(o)
    }

    #[cfg(any(test, not(vesper_port)))]
    fn emitting_package_rust(&self, o: Origin) -> Result<PackageId, ForgeError> {
        match o {
            Origin::Source { package } => Ok(package),
            Origin::Expansion(x) => Ok(self.expansion(x)?.macro_package),
        }
    }

    // ----- environments ---------------------------------------------------

    /// Brings `def` into `package`'s top-level environment as `name`.
    /// The definition must be visible from `package`.
    pub fn declare_global(
        &mut self,
        package: PackageId,
        name: &str,
        def: DefId,
    ) -> Result<(), ForgeError> {
        self.registry.visible_from(package, def)?;
        let symbol = self.intern(name)?;
        let scope = self.module_scope(package)?;
        self.globals.push(GlobalBinding {
            symbol,
            scopes: ScopeSet::single(scope),
            def,
        });
        Ok(())
    }

    /// Lexes trusted source text of `package` (fixture/host lexer). Never use
    /// this for guest output: the tokens receive source origin.
    pub fn lex_source(
        &mut self,
        package: PackageId,
        src: &str,
    ) -> Result<Vec<HostToken>, ForgeError> {
        let scope = self.module_scope(package)?;
        lex_generated(src)
            .into_iter()
            .map(|g| {
                Ok(HostToken {
                    kind: g.kind,
                    text: self.intern(&g.text)?,
                    scopes: ScopeSet::single(scope),
                    origin: Origin::Source { package },
                    claimed_def: None,
                    reported_span: None,
                })
            })
            .collect()
    }

    /// Adds a minted scope to every token (Flatt's add-scope, e.g. for a
    /// compiler-chosen use-site scope).
    pub fn add_scope(&self, tokens: &mut [HostToken], scope: ScopeId) -> Result<(), ForgeError> {
        self.validate_scope(scope)?;
        for t in tokens {
            t.scopes.insert(scope);
        }
        Ok(())
    }

    // ----- expansions -----------------------------------------------------

    /// Starts expanding macro `macro_def` at `site`. Each caller argument is
    /// stored in a host arena and a fresh splice handle is returned for it.
    pub fn begin_expansion(
        &mut self,
        macro_def: DefId,
        site: InvocationSite,
        caller_args: Vec<Vec<HostToken>>,
    ) -> Result<Expansion, ForgeError> {
        #[cfg(vesper_port)]
        let (root_caller, invoking_package) = self.check_begin_expansion(macro_def, site)?;
        #[cfg(not(vesper_port))]
        let (root_caller, invoking_package) = self.check_begin_expansion_rust(macro_def, site)?;
        // The invoking code must be able to name the macro.
        self.registry.visible_from(invoking_package, macro_def)?;
        for arg in &caller_args {
            for t in arg {
                self.validate_token(t)?;
            }
        }
        let macro_package = macro_def.package;
        self.module_scope(macro_package)?;
        let id = ExpansionId {
            session: self.session,
            index: self.expansions.mint()?,
        };
        let intro_scope = self.fresh_scope()?;
        let mut arena = BTreeMap::new();
        let mut splices = Vec::with_capacity(caller_args.len());
        for arg in caller_args {
            let nonce = self.splices.mint()?;
            arena.insert(nonce, arg);
            splices.push(SpliceHandle {
                session: self.session,
                expansion: id,
                nonce,
            });
        }
        self.expansion_state.insert(
            id.index,
            ExpansionState {
                record: ExpansionRecord {
                    id,
                    macro_def,
                    macro_package,
                    site,
                    root_caller,
                    intro_scope,
                },
                arena,
                status: ExpansionStatus::Open,
                typed_alive: None,
            },
        );
        Ok(Expansion { id, splices })
    }

    /// Finishes an expansion from a structured quotation. Generated tokens
    /// receive the macro's definition-site scope plus the fresh introduction
    /// scope and macro origin; antiquotes are replaced by the host's stored
    /// caller syntax, which keeps its own origin and scopes.
    ///
    /// The expansion is closed whether or not this succeeds.
    pub fn finish_quotation(
        &mut self,
        id: ExpansionId,
        q: &Quotation,
    ) -> Result<Vec<HostToken>, ForgeError> {
        self.open(id)?;
        let result = self.expand_items(id, &q.items);
        self.close(id, result.is_ok());
        result
    }

    /// Finishes an expansion whose macro produced flat generated tokens with
    /// no splice evidence: every token is attributed to the macro.
    pub fn finish_generated(
        &mut self,
        id: ExpansionId,
        tokens: Vec<GeneratedToken>,
    ) -> Result<Vec<HostToken>, ForgeError> {
        let items: Vec<QuoteItem> = tokens.into_iter().map(QuoteItem::Token).collect();
        self.finish_quotation(id, &Quotation { items })
    }

    /// Closes an open expansion as failed (e.g. the guest reported errors).
    pub fn abandon(&mut self, id: ExpansionId) -> Result<(), ForgeError> {
        self.open(id)?;
        self.close(id, false);
        Ok(())
    }

    /// Retire a typed quotation after a failed check. Parsing and resolution
    /// can fail after syntax construction closed the splice arena, so this
    /// also retires finished expansions and is idempotent on failed ones.
    pub fn reject_expr(&mut self, id: ExpansionId) -> Result<(), ForgeError> {
        let state = self.state(id)?;
        if state.typed_alive.is_none() {
            return Err(ForgeError::ExpansionNotFinished(id));
        }
        self.close(id, false);
        Ok(())
    }

    pub(crate) fn typed_bind_expansion(
        &mut self,
        id: ExpansionId,
        alive: std::sync::Arc<std::sync::atomic::AtomicBool>,
    ) -> Result<(), ForgeError> {
        self.open(id)?;
        self.expansion_state
            .get_mut(&id.index)
            .expect("validated expansion")
            .typed_alive = Some(alive);
        Ok(())
    }
    pub(crate) fn typed_retire_count(&self) -> usize {
        self.expansion_state.len()
    }
    pub(crate) fn retire_typed_expansions(&mut self) {
        for state in self.expansion_state.values_mut() {
            if state.status == ExpansionStatus::Open
                && state
                    .typed_alive
                    .as_ref()
                    .is_some_and(|alive| !alive.load(std::sync::atomic::Ordering::Relaxed))
            {
                state.status = ExpansionStatus::Failed;
                state.arena.clear();
            }
        }
    }
    #[cfg(vesper_port)]
    fn open(&self, id: ExpansionId) -> Result<(), ForgeError> {
        let (status, typed_alive) = match self.expansion_state.get(&id.index) {
            None => (crate::port::EXP_STATUS_MISSING, true),
            Some(st) => {
                let s = match st.status {
                    ExpansionStatus::Open => crate::port::EXP_STATUS_OPEN,
                    ExpansionStatus::Finished => crate::port::EXP_STATUS_FINISHED,
                    ExpansionStatus::Failed => crate::port::EXP_STATUS_FAILED,
                };
                let alive = st
                    .typed_alive
                    .as_ref()
                    .is_none_or(|a| a.load(std::sync::atomic::Ordering::Relaxed));
                (s, alive)
            }
        };
        crate::port::host_check_expansion_open(id, self.session, status, typed_alive)
    }

    #[cfg(not(vesper_port))]
    fn open(&self, id: ExpansionId) -> Result<(), ForgeError> {
        self.open_rust(id)
    }

    #[cfg(any(test, not(vesper_port)))]
    fn open_rust(&self, id: ExpansionId) -> Result<(), ForgeError> {
        let state = self.state_rust(id)?;
        if state
            .typed_alive
            .as_ref()
            .is_some_and(|alive| !alive.load(std::sync::atomic::Ordering::Relaxed))
        {
            return Err(ForgeError::ExpansionClosed(id));
        }
        match state.status {
            ExpansionStatus::Open => Ok(()),
            _ => Err(ForgeError::ExpansionClosed(id)),
        }
    }

    fn close(&mut self, id: ExpansionId, ok: bool) {
        if let Some(st) = self.expansion_state.get_mut(&id.index) {
            if let Some(alive) = &st.typed_alive {
                alive.store(false, std::sync::atomic::Ordering::Relaxed);
            }
            st.status = if ok {
                ExpansionStatus::Finished
            } else {
                ExpansionStatus::Failed
            };
            st.arena.clear();
        }
    }

    fn expand_items(
        &mut self,
        id: ExpansionId,
        items: &[QuoteItem],
    ) -> Result<Vec<HostToken>, ForgeError> {
        let lim = self.quote_limits;
        Self::check_quote_bounds(items.len(), 0, 0, 0, lim)?;
        let rec = self.state(id)?.record.clone();
        let mut gen_scopes = ScopeSet::single(self.module_scope(rec.macro_package)?);
        gen_scopes.insert(rec.intro_scope);
        let mut out: Vec<HostToken> = Vec::new();
        let mut text_bytes = 0usize;
        let mut splices = 0usize;
        for item in items {
            match item {
                QuoteItem::Token(g) => {
                    text_bytes = text_bytes.saturating_add(g.text.len());
                    out.push(HostToken {
                        kind: g.kind,
                        text: self.intern(&g.text)?,
                        scopes: gen_scopes.clone(),
                        origin: Origin::Expansion(id),
                        claimed_def: g.claimed_def,
                        reported_span: g.reported_span,
                    });
                }
                QuoteItem::Splice(h) => {
                    splices += 1;
                    Self::check_quote_bounds(items.len(), splices, out.len(), text_bytes, lim)?;
                    let stored = self.lookup_splice(id, *h)?;
                    for t in stored {
                        text_bytes = text_bytes.saturating_add(self.text(t.text).len());
                    }
                    out.extend(stored.iter().cloned());
                }
            }
            Self::check_quote_bounds(items.len(), splices, out.len(), text_bytes, lim)?;
        }
        check_delimiters(&out, lim.max_depth)?;
        Ok(out)
    }

    #[cfg(vesper_port)]
    fn check_begin_expansion(
        &self,
        macro_def: DefId,
        site: InvocationSite,
    ) -> Result<(PackageId, PackageId), ForgeError> {
        let info = self.registry.definition(macro_def);
        let def_known = info.is_some();
        let def_is_macro = info.is_some_and(|i| i.kind == DefKind::Macro);
        let (pkg_known, parent_status) = match site {
            InvocationSite::Source(p) => (self.registry.package(p).is_some(), 0),
            InvocationSite::Expansion(parent) => {
                let status = match self.expansion_state.get(&parent.index) {
                    None => crate::port::EXP_STATUS_MISSING,
                    Some(st) => match st.status {
                        ExpansionStatus::Open => crate::port::EXP_STATUS_OPEN,
                        ExpansionStatus::Finished => crate::port::EXP_STATUS_FINISHED,
                        ExpansionStatus::Failed => crate::port::EXP_STATUS_FAILED,
                    },
                };
                (false, status)
            }
        };
        crate::port::host_check_begin_expansion(
            macro_def,
            def_known,
            def_is_macro,
            site,
            pkg_known,
            self.session,
            parent_status,
        )?;
        Ok(match site {
            InvocationSite::Source(p) => (p, p),
            InvocationSite::Expansion(parent) => {
                let rec = &self.expansion_state[&parent.index].record;
                (rec.root_caller, rec.macro_package)
            }
        })
    }

    #[cfg(any(test, not(vesper_port)))]
    fn check_begin_expansion_rust(
        &self,
        macro_def: DefId,
        site: InvocationSite,
    ) -> Result<(PackageId, PackageId), ForgeError> {
        let info = self
            .registry
            .definition(macro_def)
            .ok_or(ForgeError::UnknownDefinition(macro_def))?;
        if info.kind != DefKind::Macro {
            return Err(ForgeError::NotAMacro(macro_def));
        }
        match site {
            InvocationSite::Source(p) => {
                if self.registry.package(p).is_none() {
                    return Err(ForgeError::UnknownPackage(p));
                }
                Ok((p, p))
            }
            InvocationSite::Expansion(parent) => {
                let st = self.state(parent)?;
                if st.status != ExpansionStatus::Finished {
                    return Err(ForgeError::ExpansionNotFinished(parent));
                }
                Ok((st.record.root_caller, st.record.macro_package))
            }
        }
    }

    #[cfg(vesper_port)]
    fn check_quote_bounds(
        items_len: usize,
        splices: usize,
        out_len: usize,
        text_bytes: usize,
        lim: QuoteLimits,
    ) -> Result<(), ForgeError> {
        crate::port::host_check_quote_bounds(items_len, splices, out_len, text_bytes, lim)
    }

    #[cfg(not(vesper_port))]
    fn check_quote_bounds(
        items_len: usize,
        splices: usize,
        out_len: usize,
        text_bytes: usize,
        lim: QuoteLimits,
    ) -> Result<(), ForgeError> {
        Self::check_quote_bounds_rust(items_len, splices, out_len, text_bytes, lim)
    }

    #[cfg(any(test, not(vesper_port)))]
    fn check_quote_bounds_rust(
        items_len: usize,
        splices: usize,
        out_len: usize,
        text_bytes: usize,
        lim: QuoteLimits,
    ) -> Result<(), ForgeError> {
        if items_len > lim.max_items {
            return Err(ForgeError::QuoteLimit {
                what: "quotation items",
                limit: lim.max_items,
            });
        }
        if splices > lim.max_splices {
            return Err(ForgeError::QuoteLimit {
                what: "splices",
                limit: lim.max_splices,
            });
        }
        if out_len > lim.max_output_tokens {
            return Err(ForgeError::QuoteLimit {
                what: "output tokens",
                limit: lim.max_output_tokens,
            });
        }
        if text_bytes > lim.max_text_bytes {
            return Err(ForgeError::QuoteLimit {
                what: "text bytes",
                limit: lim.max_text_bytes,
            });
        }
        Ok(())
    }

    #[cfg(vesper_port)]
    fn lookup_splice(&self, id: ExpansionId, h: SpliceHandle) -> Result<&[HostToken], ForgeError> {
        let exp_exists = self.expansion_state.contains_key(&h.expansion.index);
        let nonce_exists = self
            .expansion_state
            .get(&id.index)
            .is_some_and(|st| st.arena.contains_key(&h.nonce));
        crate::port::host_check_splice(id, h, self.session, exp_exists, nonce_exists)?;
        Ok(self.expansion_state[&id.index].arena[&h.nonce].as_slice())
    }

    #[cfg(not(vesper_port))]
    fn lookup_splice(&self, id: ExpansionId, h: SpliceHandle) -> Result<&[HostToken], ForgeError> {
        self.lookup_splice_rust(id, h)
    }

    #[cfg(any(test, not(vesper_port)))]
    fn lookup_splice_rust(
        &self,
        id: ExpansionId,
        h: SpliceHandle,
    ) -> Result<&[HostToken], ForgeError> {
        if h.session != self.session || h.expansion.session != self.session {
            return Err(ForgeError::Splice {
                fault: SpliceFault::Foreign,
                handle: h,
            });
        }
        if h.expansion != id {
            let fault = if self.expansion_state.contains_key(&h.expansion.index) {
                SpliceFault::Stale
            } else {
                SpliceFault::Forged
            };
            return Err(ForgeError::Splice { fault, handle: h });
        }
        self.expansion_state[&id.index]
            .arena
            .get(&h.nonce)
            .map(Vec::as_slice)
            .ok_or(ForgeError::Splice {
                fault: SpliceFault::Forged,
                handle: h,
            })
    }
}

#[cfg(vesper_port)]
pub(crate) use crate::port::check_delimiters;

#[cfg(not(vesper_port))]
pub(crate) fn check_delimiters(tokens: &[HostToken], max_depth: usize) -> Result<(), ForgeError> {
    let mut stack = Vec::new();
    for (i, t) in tokens.iter().enumerate() {
        match t.kind {
            TokenKind::Open(d) => {
                stack.push(d);
                if stack.len() > max_depth {
                    return Err(ForgeError::QuoteLimit {
                        what: "nesting depth",
                        limit: max_depth,
                    });
                }
            }
            TokenKind::Close(d) if stack.pop() != Some(d) => {
                return Err(ForgeError::UnbalancedDelimiters { token: i });
            }
            _ => {}
        }
    }
    if !stack.is_empty() {
        return Err(ForgeError::UnbalancedDelimiters {
            token: tokens.len(),
        });
    }
    Ok(())
}

#[cfg(all(test, vesper_port))]
mod port_tests {
    use super::*;
    use crate::registry::{DefInfo, PackageInfo, Visibility};
    use crate::token::TokenKind;
    use std::collections::BTreeSet;
    use std::hint::black_box;
    use std::time::Instant;

    fn sample_host() -> (HygieneHost, PackageId, Expansion, ExpansionId, ScopeId) {
        let mut reg = DefinitionRegistry::new();
        let pkg = PackageId(1);
        reg.add_package(PackageInfo {
            id: pkg,
            name: "app".into(),
            dependencies: BTreeSet::new(),
        })
        .expect("add package");
        let macro_def = DefId {
            package: pkg,
            item: 0,
        };
        reg.add_definition(DefInfo {
            id: macro_def,
            path: "m".into(),
            kind: DefKind::Macro,
            visibility: Visibility::Public,
        })
        .expect("add def");
        let mut host = HygieneHost::new(SessionId(7), reg);
        let mod_scope = host.module_scope(pkg).expect("module scope");
        let arg = host.lex_source(pkg, "x").expect("lex");
        let exp_open = host
            .begin_expansion(macro_def, InvocationSite::Source(pkg), vec![arg.clone()])
            .expect("begin open");
        let exp_finished = host
            .begin_expansion(macro_def, InvocationSite::Source(pkg), vec![arg])
            .expect("begin finished");
        host.finish_generated(exp_finished.id, Vec::new())
            .expect("finish");
        (host, pkg, exp_open, exp_finished.id, mod_scope)
    }

    #[test]
    fn validate_scope_matches_rust() {
        let (host, _, _, _, valid_scope) = sample_host();
        let cases = [
            valid_scope,
            ScopeId {
                session: SessionId(7),
                index: 99,
            },
            ScopeId {
                session: SessionId(8),
                index: valid_scope.index,
            },
        ];
        for s in cases {
            assert_eq!(host.validate_scope(s), host.validate_scope_rust(s));
        }
    }

    #[test]
    fn validate_token_matches_rust() {
        let (host, pkg, exp_open, exp_finished, valid_scope) = sample_host();
        let sym_ok = Symbol(0);
        let sym_bad = Symbol(999);
        let scopes_ok = ScopeSet::single(valid_scope);
        let mut scopes_forged = ScopeSet::single(valid_scope);
        scopes_forged.insert(ScopeId {
            session: SessionId(7),
            index: 99,
        });
        let origins = [
            Origin::Source { package: pkg },
            Origin::Source {
                package: PackageId(99),
            },
            Origin::Expansion(exp_finished),
            Origin::Expansion(exp_open.id),
            Origin::Expansion(ExpansionId {
                session: SessionId(7),
                index: 99,
            }),
            Origin::Expansion(ExpansionId {
                session: SessionId(9),
                index: exp_finished.index,
            }),
        ];
        for scopes in [&scopes_ok, &scopes_forged] {
            for sym in [sym_ok, sym_bad] {
                for origin in origins {
                    let tok = HostToken {
                        kind: TokenKind::Ident,
                        text: sym,
                        scopes: scopes.clone(),
                        origin,
                        claimed_def: None,
                        reported_span: None,
                    };
                    assert_eq!(host.validate_token(&tok), host.validate_token_rust(&tok));
                }
            }
        }
    }

    #[test]
    fn lookup_splice_matches_rust() {
        let (host, _, exp_open, exp_finished, _) = sample_host();
        let valid_handle = exp_open.splices[0];
        let handles = [
            valid_handle,
            SpliceHandle {
                session: SessionId(99),
                ..valid_handle
            },
            SpliceHandle {
                expansion: ExpansionId {
                    session: SessionId(99),
                    index: exp_open.id.index,
                },
                ..valid_handle
            },
            SpliceHandle {
                expansion: exp_finished,
                ..valid_handle
            },
            SpliceHandle {
                expansion: ExpansionId {
                    session: SessionId(7),
                    index: 999,
                },
                ..valid_handle
            },
            SpliceHandle {
                nonce: 999,
                ..valid_handle
            },
        ];
        for h in handles {
            assert_eq!(
                host.lookup_splice(exp_open.id, h),
                host.lookup_splice_rust(exp_open.id, h)
            );
        }
    }

    #[test]
    #[ignore = "ABBA speed benchmark"]
    fn host_validate_and_splice_speed() {
        let (host, _pkg, exp_open, exp_finished, valid_scope) = sample_host();
        let valid_tok = HostToken {
            kind: TokenKind::Ident,
            text: Symbol(0),
            scopes: ScopeSet::single(valid_scope),
            origin: Origin::Expansion(exp_finished),
            claimed_def: None,
            reported_span: None,
        };
        let bad_tok = HostToken {
            kind: TokenKind::Ident,
            text: Symbol(0),
            scopes: ScopeSet::single(valid_scope),
            origin: Origin::Source {
                package: PackageId(99),
            },
            claimed_def: None,
            reported_span: None,
        };
        let h_ok = exp_open.splices[0];
        let h_stale = SpliceHandle {
            expansion: exp_finished,
            ..h_ok
        };
        const ITERS: usize = 50_000;
        let run_rust = || {
            let mut ok = 0u64;
            for _ in 0..ITERS {
                ok += u64::from(host.validate_token_rust(&valid_tok).is_ok());
                ok += u64::from(host.validate_token_rust(&bad_tok).is_err());
                ok += u64::from(host.lookup_splice_rust(exp_open.id, h_ok).is_ok());
                ok += u64::from(host.lookup_splice_rust(exp_open.id, h_stale).is_err());
            }
            ok
        };
        let run_vesper = || {
            let mut ok = 0u64;
            for _ in 0..ITERS {
                ok += u64::from(host.validate_token(&valid_tok).is_ok());
                ok += u64::from(host.validate_token(&bad_tok).is_err());
                ok += u64::from(host.lookup_splice(exp_open.id, h_ok).is_ok());
                ok += u64::from(host.lookup_splice(exp_open.id, h_stale).is_err());
            }
            ok
        };
        assert_eq!(run_rust(), run_vesper());
        let t0 = Instant::now();
        black_box(run_rust());
        let r0 = t0.elapsed();
        let t1 = Instant::now();
        black_box(run_vesper());
        let v0 = t1.elapsed();
        let t2 = Instant::now();
        black_box(run_vesper());
        let v1 = t2.elapsed();
        let t3 = Instant::now();
        black_box(run_rust());
        let r1 = t3.elapsed();
        let rust_s = (r0 + r1).as_secs_f64();
        let vesper_s = (v0 + v1).as_secs_f64();
        println!(
            "ABBA host_validate_and_splice: rust={rust_s:.6}s vesper={vesper_s:.6}s ratio={:.3}x",
            vesper_s / rust_s
        );
    }

    #[test]
    fn check_begin_expansion_matches_rust() {
        let (mut host, pkg, exp_open, exp_finished, _) = sample_host();
        let macro_def = DefId {
            package: pkg,
            item: 0,
        };
        let fn_def = DefId {
            package: pkg,
            item: 1,
        };
        host.registry
            .add_definition(DefInfo {
                id: fn_def,
                path: "f".into(),
                kind: DefKind::Function,
                visibility: Visibility::Public,
            })
            .expect("add fn def");
        let unknown_def = DefId {
            package: pkg,
            item: 99,
        };
        let sites = [
            InvocationSite::Source(pkg),
            InvocationSite::Source(PackageId(99)),
            InvocationSite::Expansion(exp_finished),
            InvocationSite::Expansion(exp_open.id),
            InvocationSite::Expansion(ExpansionId {
                session: SessionId(7),
                index: 99,
            }),
            InvocationSite::Expansion(ExpansionId {
                session: SessionId(8),
                index: exp_finished.index,
            }),
        ];
        for def in [macro_def, fn_def, unknown_def] {
            for site in sites {
                assert_eq!(
                    host.check_begin_expansion(def, site),
                    host.check_begin_expansion_rust(def, site)
                );
            }
        }
    }

    #[test]
    fn check_quote_bounds_matches_rust() {
        let lim = QuoteLimits {
            max_items: 4,
            max_output_tokens: 8,
            max_text_bytes: 16,
            max_splices: 2,
            max_depth: 4,
        };
        let cases = [
            (0, 0, 0, 0),
            (4, 2, 8, 16),
            (5, 2, 8, 16),
            (4, 3, 8, 16),
            (4, 2, 9, 16),
            (4, 2, 8, 17),
            (5, 3, 9, 17),
        ];
        for (items, splices, out, bytes) in cases {
            assert_eq!(
                HygieneHost::check_quote_bounds(items, splices, out, bytes, lim),
                HygieneHost::check_quote_bounds_rust(items, splices, out, bytes, lim)
            );
        }
    }

    #[test]
    #[ignore = "ABBA speed benchmark"]
    fn host_expansion_and_bounds_speed() {
        let (host, pkg, exp_open, exp_finished, _) = sample_host();
        let macro_def = DefId {
            package: pkg,
            item: 0,
        };
        let lim = QuoteLimits::default();
        const ITERS: usize = 50_000;
        let run_rust = || {
            let mut ok = 0u64;
            for _ in 0..ITERS {
                ok += u64::from(
                    host.check_begin_expansion_rust(
                        macro_def,
                        InvocationSite::Expansion(exp_finished),
                    )
                    .is_ok(),
                );
                ok += u64::from(
                    host.check_begin_expansion_rust(
                        macro_def,
                        InvocationSite::Expansion(exp_open.id),
                    )
                    .is_err(),
                );
                ok += u64::from(HygieneHost::check_quote_bounds_rust(10, 1, 10, 64, lim).is_ok());
                ok += u64::from(
                    HygieneHost::check_quote_bounds_rust(100_000, 1, 10, 64, lim).is_err(),
                );
            }
            ok
        };
        let run_vesper = || {
            let mut ok = 0u64;
            for _ in 0..ITERS {
                ok += u64::from(
                    host.check_begin_expansion(macro_def, InvocationSite::Expansion(exp_finished))
                        .is_ok(),
                );
                ok += u64::from(
                    host.check_begin_expansion(macro_def, InvocationSite::Expansion(exp_open.id))
                        .is_err(),
                );
                ok += u64::from(HygieneHost::check_quote_bounds(10, 1, 10, 64, lim).is_ok());
                ok += u64::from(HygieneHost::check_quote_bounds(100_000, 1, 10, 64, lim).is_err());
            }
            ok
        };
        assert_eq!(run_rust(), run_vesper());
        let t0 = Instant::now();
        black_box(run_rust());
        let r0 = t0.elapsed();
        let t1 = Instant::now();
        black_box(run_vesper());
        let v0 = t1.elapsed();
        let t2 = Instant::now();
        black_box(run_vesper());
        let v1 = t2.elapsed();
        let t3 = Instant::now();
        black_box(run_rust());
        let r1 = t3.elapsed();
        let rust_s = (r0 + r1).as_secs_f64();
        let vesper_s = (v0 + v1).as_secs_f64();
        println!(
            "ABBA host_expansion_and_bounds: rust={rust_s:.6}s vesper={vesper_s:.6}s ratio={:.3}x",
            vesper_s / rust_s
        );
    }

    #[test]
    fn check_expansion_state_and_open_matches_rust() {
        let (mut host, pkg, exp_open, exp_finished, _) = sample_host();
        let macro_def = DefId {
            package: pkg,
            item: 0,
        };
        let exp_dead = host
            .begin_expansion(macro_def, InvocationSite::Source(pkg), Vec::new())
            .expect("begin dead");
        host.typed_bind_expansion(
            exp_dead.id,
            std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false)),
        )
        .expect("bind");
        let ids = [
            exp_open.id,
            exp_finished,
            exp_dead.id,
            ExpansionId {
                session: SessionId(7),
                index: 99,
            },
            ExpansionId {
                session: SessionId(8),
                index: exp_open.id.index,
            },
        ];
        for id in ids {
            assert_eq!(host.state(id).is_ok(), host.state_rust(id).is_ok());
            if let (Err(a), Err(b)) = (host.state(id), host.state_rust(id)) {
                assert_eq!(a, b);
            }
            assert_eq!(host.open(id), host.open_rust(id));
        }
    }

    #[test]
    #[ignore = "ABBA speed benchmark"]
    fn host_open_state_speed() {
        let (host, _, exp_open, exp_finished, _) = sample_host();
        const ITERS: usize = 50_000;
        let run_rust = || {
            let mut ok = 0u64;
            for _ in 0..ITERS {
                ok += u64::from(host.open_rust(exp_open.id).is_ok());
                ok += u64::from(host.open_rust(exp_finished).is_err());
                ok += u64::from(host.state_rust(exp_finished).is_ok());
            }
            ok
        };
        let run_vesper = || {
            let mut ok = 0u64;
            for _ in 0..ITERS {
                ok += u64::from(host.open(exp_open.id).is_ok());
                ok += u64::from(host.open(exp_finished).is_err());
                ok += u64::from(host.state(exp_finished).is_ok());
            }
            ok
        };
        assert_eq!(run_rust(), run_vesper());
        let t0 = Instant::now();
        black_box(run_rust());
        let r0 = t0.elapsed();
        let t1 = Instant::now();
        black_box(run_vesper());
        let v0 = t1.elapsed();
        let t2 = Instant::now();
        black_box(run_vesper());
        let v1 = t2.elapsed();
        let t3 = Instant::now();
        black_box(run_rust());
        let r1 = t3.elapsed();
        let rust_s = (r0 + r1).as_secs_f64();
        let vesper_s = (v0 + v1).as_secs_f64();
        println!(
            "ABBA host_open_state: rust={rust_s:.6}s vesper={vesper_s:.6}s ratio={:.3}x",
            vesper_s / rust_s
        );
    }

    #[test]
    fn intern_limit_and_module_scope_match_rust() {
        let mut reg = DefinitionRegistry::new();
        let pkg = PackageId(1);
        reg.add_package(PackageInfo {
            id: pkg,
            name: "app".into(),
            dependencies: BTreeSet::new(),
        })
        .unwrap();
        let limits = IdentityLimits {
            max_symbols: 1,
            ..IdentityLimits::default()
        };
        let mut host = HygieneHost::with_limits(SessionId(1), reg, limits, QuoteLimits::default());
        assert_eq!(host.intern("a"), Ok(Symbol(0)));
        assert_eq!(
            host.intern("b"),
            Err(ForgeError::IdentityExhausted {
                kind: IdentityKind::Symbol,
                limit: 1,
            })
        );
        assert!(host.module_scope(pkg).is_ok());
        assert_eq!(
            host.module_scope(PackageId(99)),
            Err(ForgeError::UnknownPackage(PackageId(99)))
        );
    }

    #[test]
    #[ignore = "ABBA speed benchmark"]
    fn schema_and_host_misc_speed() {
        let mut reg = DefinitionRegistry::new();
        let pkg = PackageId(1);
        reg.add_package(PackageInfo {
            id: pkg,
            name: "app".into(),
            dependencies: BTreeSet::new(),
        })
        .unwrap();
        let host = HygieneHost::new(SessionId(1), reg);
        const ITERS: usize = 50_000;
        let run_rust = || {
            let mut ok = 0u64;
            for _ in 0..ITERS {
                ok += u64::from(1u32 == 1u32);
                ok += u64::from(host.registry.package(pkg).is_some());
                ok += u64::from(host.registry.package(PackageId(99)).is_none());
            }
            ok
        };
        let run_vesper = || {
            let mut ok = 0u64;
            for _ in 0..ITERS {
                ok += u64::from(crate::port::check_schema("g", 1, 1).is_ok());
                ok += u64::from(
                    crate::port::host_check_package_known(
                        pkg,
                        host.registry.package(pkg).is_some(),
                    )
                    .is_ok(),
                );
                ok += u64::from(
                    crate::port::host_check_package_known(
                        PackageId(99),
                        host.registry.package(PackageId(99)).is_some(),
                    )
                    .is_err(),
                );
            }
            ok
        };
        assert_eq!(run_rust(), run_vesper());
        let t0 = Instant::now();
        black_box(run_rust());
        let r0 = t0.elapsed();
        let t1 = Instant::now();
        black_box(run_vesper());
        let v0 = t1.elapsed();
        let t2 = Instant::now();
        black_box(run_vesper());
        let v1 = t2.elapsed();
        let t3 = Instant::now();
        black_box(run_rust());
        let r1 = t3.elapsed();
        let rust_s = (r0 + r1).as_secs_f64();
        let vesper_s = (v0 + v1).as_secs_f64();
        println!(
            "ABBA schema_and_host_misc: rust={rust_s:.6}s vesper={vesper_s:.6}s ratio={:.3}x",
            vesper_s / rust_s
        );
    }

    #[test]
    fn emitting_package_matches_rust() {
        let (host, pkg, exp_open, exp_finished, _) = sample_host();
        for o in [
            Origin::Source { package: pkg },
            Origin::Expansion(exp_open.id),
            Origin::Expansion(exp_finished),
            Origin::Expansion(ExpansionId {
                session: SessionId(7),
                index: 99,
            }),
        ] {
            assert_eq!(host.emitting_package(o), host.emitting_package_rust(o));
        }
    }
}
