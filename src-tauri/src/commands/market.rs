use super::*;

//
// The catalogue and the instance table. Everything here reads or writes two
// things: the package cache under `<root>/market`, and the instance table at
// `<root>/services/instances.json`.
//
// The commands that touch Docker — enabling an instance, starting it — arrived
// one round later than the rest, and the order was deliberate: they need the
// generate path to render from the instance table, and until that swap landed
// they would have been buttons that wrote a row nothing rendered.

/// Has this machine got a catalogue, where from, and how old is it?
///
/// Every field can be absent, and the absence is the useful part: with nothing
/// embedded, a fresh install has nothing at all, and "no catalogue yet" is a
/// different sentence from "the catalogue is empty".
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MarketStatus {
    /// False before the first refresh. The market page shows a gate rather than
    /// an empty list.
    pub fetched: bool,
    pub sequence: Option<u64>,
    pub generated_at: Option<String>,
    pub expires: Option<String>,
    /// `local`, or absent when nothing has been fetched.
    pub source_kind: Option<String>,
    pub source_location: Option<String>,
    pub packages: usize,
    pub installed: usize,
    /// Whether the **cached index** was signature-verified when it arrived.
    ///
    /// Not whether this build *can* verify. Those are different sentences and
    /// only this one belongs on a screen: a machine that pins the official key
    /// still holds an unverified catalogue whenever the last refresh came from
    /// a directory somebody picked, which is every offline install.
    pub signed: bool,
    /// Whether `policy.market.requireSignature` is set. Reported separately
    /// from `signed` because the pair is the whole story: required and not
    /// happening is a refusal a user needs explained.
    pub signature_required: bool,
    /// The key id that verified it, so a screen can name what it trusted.
    ///
    /// `None` whenever `signed` is false. Present so the two states a user can
    /// be in — verified by the official key, verified by their organisation's
    /// mirror key — are distinguishable, which "signed: true" alone cannot do.
    pub verified_by: Option<String>,
    /// The bundle an administrator pointed this machine at, if any. Shown so
    /// the source line does not look like a path the user chose.
    pub offline_bundle: Option<String>,
    /// Whether a policy says anything at all about the market, so the page can
    /// explain a refusal before it happens rather than after.
    pub constrained: bool,
}

/// One row of the market list: what is published, and what is here.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MarketPackage {
    pub service: String,
    pub category: String,
    pub name: BTreeMap<String, String>,
    pub summary: BTreeMap<String, String>,
    pub capabilities: Vec<String>,
    /// Search terms the index publishes, so that `mysql` is findable by typing
    /// `database` and by typing `mariadb`.
    ///
    /// The registry has carried these since v1 and this struct dropped them, so
    /// the catalogue had no search at all — twenty-five services and a hundred
    /// versions, found by opening categories one at a time.
    pub keywords: Vec<String>,
    /// Whether two versions may run at once, so a card can say so before
    /// anything is downloaded.
    pub multiple: bool,
    /// Who publishes it, when the index says.
    ///
    /// Dropped here for as long as the field existed, which is exactly what
    /// happened to `keywords` above and has the same consequence: every
    /// published package names a maintainer, and no screen has ever shown one.
    /// A catalogue that means to carry third-party packages cannot leave that
    /// out — it is the fact a person weighs before installing somebody else's
    /// compose fragment.
    pub maintainer: Option<String>,
    pub versions: Vec<MarketVersion>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct MarketVersion {
    pub version: String,
    /// What `latest` resolves to.
    pub recommended: bool,
    /// `supported`, `deprecated` or `eol`. An `eol` version is listed and
    /// installable; the picker hides it behind "show older versions" rather
    /// than withdrawing it, because somebody's workspace may name it.
    pub support: String,
    pub eol_date: Option<String>,
    pub size_bytes: Option<u64>,
    /// Whether the package is already on this machine.
    pub installed: bool,
    /// Whether an instance is using it, so the UI can refuse an uninstall
    /// before the filesystem does.
    pub in_use: bool,
    /// How many of this version's files this workspace has taken over.
    ///
    /// On the row rather than behind a click, because it is the answer to "why
    /// does this behave unlike the documentation" — and a person asking that
    /// question is not going to open a sheet they have no reason to suspect.
    pub overridden: usize,
}

/// One installed instance, as the front end needs it.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InstanceRow {
    pub id: String,
    pub service: String,
    pub version: String,
    pub enabled: bool,
    /// Holds the pre-package name, so a project's `DB_HOST=stackvo-mysql`
    /// reaches it.
    pub primary: bool,
    pub container: String,
    pub aliases: Vec<String>,
    pub ports: BTreeMap<String, u16>,
    /// Absent when the package this instance names is not installed — which is
    /// a state a user has to be able to see, not an error that hides the row.
    pub package_present: bool,
}

fn market_root(state: &State<'_, AppState>) -> Result<std::path::PathBuf> {
    state.root()
}

#[tauri::command]
pub fn market_status(state: State<'_, AppState>) -> Result<MarketStatus> {
    let root = market_root(&state)?;
    let registry = crate::market::cached(&root)?;
    let source = crate::market::remembered(&root)?;
    let tree = crate::market::catalogue(&root)?;
    let installed = crate::pkg::Catalogue::services(&tree)
        .iter()
        .map(|s| crate::pkg::Catalogue::versions(&tree, s).len())
        .sum();

    Ok(MarketStatus {
        fetched: registry.is_some(),
        sequence: registry.as_ref().map(|r| r.sequence),
        generated_at: registry.as_ref().map(|r| r.generated_at.clone()),
        expires: registry.as_ref().and_then(|r| r.expires.clone()),
        source_kind: source.as_ref().map(|s| s.kind.clone()),
        source_location: source.as_ref().map(|s| s.location.clone()),
        packages: registry.as_ref().map(|r| r.packages.len()).unwrap_or(0),
        installed,
        // What the last refresh actually did, read back from `source.json`.
        // This was a hard-coded `false` for as long as no key was pinned, and
        // it was true by accident rather than by measurement — the kind of
        // field that stays behind after the thing it describes changes.
        signed: source.as_ref().is_some_and(|s| s.verified_by.is_some()),
        verified_by: source.as_ref().and_then(|s| s.verified_by.clone()),
        signature_required: crate::policy::current().market().require_signature,
        offline_bundle: crate::policy::current()
            .market()
            .offline_bundle
            .as_ref()
            .map(|p| p.display().to_string()),
        constrained: crate::policy::current().constrains_market(),
    })
}

/// Read a catalogue from a directory and cache it.
///
/// The only source this build has. `location` is a path the user chose — an
/// offline bundle, or a checkout of the packages repository — so it is treated
/// as input rather than as configuration: the source is remembered, not
/// obeyed, and `market::LocalSource` still refuses a path that walks out of it.
#[tauri::command]
pub async fn market_refresh(state: State<'_, AppState>, location: String) -> Result<MarketStatus> {
    let root = state.root()?;
    let market = crate::policy::current().market();

    // An administrator's bundle wins over the path the user picked, and that is
    // the whole of what `market.offlineBundle` does. Nothing is embedded, so on
    // an air-gapped machine this is not an enterprise extra —
    // it is the only way a catalogue ever arrives.
    // The bundle first, then the mirror, then what the user typed. An offline
    // bundle beats a `registryUrl` because a machine given one is a machine
    // that was not expected to reach anything.
    let location = market
        .offline_bundle
        .as_ref()
        .map(|bundle| bundle.display().to_string())
        .or_else(|| market.registry_url.clone())
        .unwrap_or(location);

    // Has this machine ever taken a *verified* index from this same source?
    // Read before the reference is rebuilt, because the reference about to be
    // written carries `verified_by: None` until the refresh fills it in — and a
    // memory that the refresh overwrites before consulting is no memory.
    //
    // Location-scoped on purpose. Pointing the app at a different catalogue is
    // a decision somebody made; carrying "that other source used to sign" over
    // to it would refuse a perfectly ordinary first refresh from a directory.
    // Or a source this build already knows signs. Without that second clause
    // there is a hole exactly one refresh wide: a machine that has never
    // refreshed remembers nothing, so the *first* refresh — the one that
    // decides what a new machine installs — would take an unsigned index from
    // the official catalogue, which is precisely what somebody on the path
    // would arrange by serving a 404 for the signature.
    let seen_signed = crate::market::known_to_sign(&location)
        || crate::market::remembered(&root)?
            .filter(|remembered| remembered.location == location)
            .and_then(|remembered| remembered.verified_by)
            .is_some();

    let mut reference = crate::market::SourceRef {
        kind: crate::market::kind_of(&location).to_string(),
        location,
        // Filled in from what the refresh actually did, below. Not from what
        // this build pins: a machine with a key still holds an unverified index
        // whenever the last refresh was unsigned, which is every refresh from a
        // directory somebody picked.
        verified_by: None,
    };
    let previous = crate::market::cached(&root)?;

    // `Trust::Unsigned` used to be the other half of this, and it is what made
    // the whole verifier unreachable: a stock machine never asked for a
    // signature, so publishing one would have changed nothing anybody could
    // see. The default is now `WhenSigned` — check what the publisher published,
    // and never go back to unsigned once they have. `requireSignature` is still
    // the one policy key that is a lock rather than a note, and it
    // still only tightens: it turns a *missing* signature into a refusal too.
    let trust = crate::market::trust_for(market.require_signature, seen_signed);

    // Off the runtime thread, and this is a requirement rather than a courtesy.
    // `Source::fetch` is synchronous — the trait is read by `pkg` and `render`,
    // neither of which should learn what a runtime is — so `HttpSource` blocks
    // on the current handle, and doing that on a runtime thread panics.
    let moved = root.clone();
    tauri::async_runtime::spawn_blocking(move || -> Result<()> {
        let source = crate::market::open(&moved, &reference)?;
        let done = crate::market::refresh(&moved, source.as_ref(), trust, previous.as_ref())?;
        // Remembered only after the index was accepted, and carrying what
        // verified it. A `source.json` written before the refresh succeeded
        // would name a source this machine never took an index from.
        reference.verified_by = done.verified_by;
        crate::market::remember(&moved, &reference)
    })
    .await
    .map_err(|e| Error::new(Code::IoError, format!("the refresh could not be run: {e}")))??;

    market_status(state)
}

// ------------------------------------------------------------- authoring

/// Write a new package under this workspace's own package tree.
///
/// Under the workspace rather than at a path the caller names, and that is a
/// boundary rather than a convenience: `root` comes from the app state and the
/// rest of the path is built here from checked components, so the webview names
/// a service and a version and never a directory. The same handle-not-a-path
/// rule `applog` and `quickcmd` state as their security model.
#[tauri::command]
pub fn package_scaffold(
    state: State<'_, AppState>,
    category: String,
    service: String,
    version: String,
    image: String,
) -> Result<crate::authoring::Report> {
    let root = state.root()?;
    crate::authoring::scaffold(
        &crate::market::dir(&root),
        &category,
        &service,
        &version,
        &image,
    )
}

/// What sealing would change, and what would still be wrong afterwards.
#[tauri::command]
pub fn package_lint(
    state: State<'_, AppState>,
    category: String,
    service: String,
    version: String,
) -> Result<crate::authoring::Report> {
    let root = state.root()?;
    crate::authoring::lint(&crate::authoring::version_dir(
        &crate::market::dir(&root),
        &category,
        &service,
        &version,
    ))
}

/// Recompute the manifest's hashes after an edit, then check the package.
#[tauri::command]
pub fn package_seal(
    state: State<'_, AppState>,
    category: String,
    service: String,
    version: String,
) -> Result<crate::authoring::Report> {
    let root = state.root()?;
    crate::authoring::reseal(&crate::authoring::version_dir(
        &crate::market::dir(&root),
        &category,
        &service,
        &version,
    ))
}

// -------------------------------------------------- workspace overrides (P)

/// The files of one installed version this workspace may take over, and which
/// of them it already has.
///
/// The list comes from the manifest rather than from the directory, so it is
/// the compose fragment, the config templates and each companion's fragment —
/// never the manifest itself. `crate::overrides` carries why that line is where
/// it is.
#[tauri::command]
pub fn package_files(
    state: State<'_, AppState>,
    service: String,
    version: String,
) -> Result<Vec<crate::overrides::OverridableFile>> {
    let root = state.root()?;
    let tree = crate::market::catalogue(&root)?;
    let manifest = tree.load(&service, &version)?;
    crate::overrides::listing(&root, &service, &version, &manifest)
}

/// Copy one published file into the workspace so it can be edited.
///
/// Returns the absolute path, because the caller's next move is to open it in
/// the user's own editor — the same return `template_override` gives, and for
/// the same reason that command gives: a box in a settings pane is a worse
/// place to edit compose YAML than whatever they already use.
#[tauri::command]
pub fn package_override(
    state: State<'_, AppState>,
    service: String,
    version: String,
    path: String,
) -> Result<String> {
    let root = state.root()?;
    let tree = crate::market::catalogue(&root)?;
    let manifest = tree.load(&service, &version)?;
    let at = crate::overrides::materialize(&root, &tree, &service, &version, &manifest, &path)?;
    Ok(at.display().to_string())
}

/// Drop the workspace's copy and go back to the published file.
///
/// Destructive by definition — the file being deleted is somebody's edit — so
/// the front end asks first. Nothing here is undoable.
#[tauri::command]
pub fn package_override_revert(
    state: State<'_, AppState>,
    service: String,
    version: String,
    path: String,
) -> Result<()> {
    let root = state.root()?;
    crate::overrides::revert(&root, &service, &version, &path)
}

#[tauri::command]
pub fn market_catalog(state: State<'_, AppState>) -> Result<Vec<MarketPackage>> {
    let root = state.root()?;
    let Some(registry) = crate::market::cached(&root)? else {
        return Ok(Vec::new());
    };
    let tree = crate::market::catalogue(&root)?;
    let table = crate::instances::Table::load(&root)?;
    // Walked once for the whole catalogue rather than per row: this is a
    // hundred version rows, and asking the filesystem a hundred times for an
    // answer one directory listing already holds is a page that gets slower
    // every time the catalogue grows.
    let overrides = crate::overrides::all(&root);

    Ok(registry
        .packages
        .iter()
        .map(|package| MarketPackage {
            service: package.service.clone(),
            category: package.category.clone(),
            name: package.name.clone(),
            summary: package.summary.clone(),
            capabilities: package.capabilities.clone(),
            keywords: package.keywords.clone(),
            multiple: package.instancing.map(|i| i.multiple).unwrap_or(false),
            maintainer: package.maintainer.clone(),
            versions: package
                .versions
                .iter()
                .map(|row| MarketVersion {
                    version: row.version.clone(),
                    recommended: row.recommended,
                    support: row.support.clone(),
                    eol_date: row.eol_date.clone(),
                    size_bytes: row.size_bytes,
                    installed: tree.dir(&package.service, &row.version).is_some(),
                    in_use: table
                        .instances
                        .iter()
                        .any(|i| i.service == package.service && i.version == row.version),
                    overridden: overrides
                        .iter()
                        .filter(|o| o.service == package.service && o.version == row.version)
                        .count(),
                })
                .collect(),
        })
        .collect())
}

#[tauri::command]
pub async fn market_install(
    state: State<'_, AppState>,
    service: String,
    version: String,
) -> Result<MarketStatus> {
    let root = state.root()?;
    let Some(registry) = crate::market::cached(&root)? else {
        return Err(
            Error::new(Code::NotFound, "no catalogue has been fetched yet")
                .with_hint(crate::hints::PACKAGE_NOT_IN_REGISTRY),
        );
    };
    let Some(reference) = crate::market::remembered(&root)? else {
        return Err(Error::new(
            Code::NotFound,
            "no source is remembered — refresh the catalogue first",
        ));
    };
    // Blocking, for the same reason the refresh is: a network source blocks on
    // the runtime handle and cannot do that from a runtime thread.
    let moved = root.clone();
    tauri::async_runtime::spawn_blocking(move || -> Result<()> {
        let source = crate::market::open(&moved, &reference)?;
        crate::market::install(
            &moved,
            source.as_ref(),
            &registry,
            &service,
            &version,
            crate::policy::current().market(),
        )
        .map(|_| ())
    })
    .await
    .map_err(|e| Error::new(Code::IoError, format!("the install could not be run: {e}")))??;

    market_status(state)
}

/// Remove a package. Refuses while an instance still names it.
///
/// The filesystem would allow it and `pkg::Tree` would then refuse to render
/// that instance — a service that is configured and cannot start, with the
/// reason two screens away. Saying no here is the same refusal, at the moment
/// somebody can act on it.
#[tauri::command]
pub async fn market_uninstall(
    state: State<'_, AppState>,
    service: String,
    version: String,
) -> Result<MarketStatus> {
    let root = state.root()?;
    let table = crate::instances::Table::load(&root)?;
    if let Some(instance) = table
        .instances
        .iter()
        .find(|i| i.service == service && i.version == version)
    {
        return Err(Error::new(
            Code::Conflict,
            format!(
                "{} is using this package. Remove the instance first",
                instance.id
            ),
        )
        .with_hint(crate::hints::REMOVE_THE_INSTANCE_FIRST));
    }

    let category = crate::market::cached(&root)?
        .and_then(|r| r.package(&service).map(|p| p.category.clone()))
        .ok_or_else(|| Error::not_found(format!("package {service}")))?;
    crate::market::uninstall(&root, &category, &service, &version)?;
    market_status(state)
}

/// What a candidate source turned out to be.
///
/// Every field is what a person needs to decide whether to use it, and the
/// unhappy ones are values rather than an error: "this address answers and its
/// index is older than yours" is a thing to know *before* pressing the button
/// that would be refused.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct SourceProbe {
    /// Exactly what was asked for, so the field and the answer cannot drift.
    pub location: String,
    /// Where the bytes were actually fetched from. Differs whenever a GitHub
    /// repository URL was translated, and showing it is the difference between
    /// "it works" and "it works, and here is why what you typed was not it".
    pub resolved: String,
    pub kind: String,
    pub reachable: bool,
    pub packages: usize,
    pub versions: usize,
    pub sequence: Option<u64>,
    pub generated_at: Option<String>,
    pub expires: Option<String>,
    /// The cached index's sequence, when there is one. With `sequence` this is
    /// the whole of whether a refresh would be refused.
    pub current_sequence: Option<u64>,
    /// True when this index is older than the one already here, which
    /// `market::refresh` refuses — T-6, replay.
    pub goes_backwards: bool,
    /// Why not, when `reachable` is false. Already translated by the front end
    /// through the error's own hint key.
    pub error: Option<String>,
    pub hint_key: Option<String>,
}

/// Try a source and report, without writing anything.
///
/// A separate command rather than a flag on `market_refresh`, because the two
/// differ in the one way that matters: this one **caches nothing and remembers
/// nothing**. A "test" that left the index behind would make the test and the
/// act the same button with different words on it.
///
/// It is also the only honest way to answer "is my address right", which was
/// otherwise a question you could only ask by doing the thing.
#[tauri::command]
pub async fn market_probe(state: State<'_, AppState>, location: String) -> Result<SourceProbe> {
    let root = state.root()?;
    let resolved = crate::market::resolve_location(&location);
    let kind = crate::market::kind_of(&location).to_string();
    let current = crate::market::cached(&root)?.map(|r| r.sequence);

    let reference = crate::market::SourceRef {
        kind: kind.clone(),
        location: location.clone(),
        // A probe verifies nothing and remembers nothing.
        verified_by: None,
    };

    // Into a scratch directory, so a probe cannot touch the real cache even by
    // accident: `refresh` writes the index it accepted, and the version of this
    // that passed the workspace root replaced a good catalogue with a probe of
    // a bad one.
    let scratch = std::env::temp_dir().join(format!("stackvo-probe-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&scratch);

    let outcome = {
        let scratch = scratch.clone();
        tauri::async_runtime::spawn_blocking(move || -> Result<crate::market::Registry> {
            let source = crate::market::open(&scratch, &reference)?;
            // `Trust::Unsigned` and `previous: None` on purpose. Trust is the
            // refresh's decision, and passing the cached index here would make
            // a backwards index an error instead of the fact this reports.
            crate::market::refresh(
                &scratch,
                source.as_ref(),
                crate::market::Trust::Unsigned,
                None,
            )
            .map(|done| done.registry)
        })
        .await
        .map_err(|e| Error::new(Code::IoError, format!("the probe could not be run: {e}")))?
    };
    let _ = std::fs::remove_dir_all(&scratch);

    Ok(match outcome {
        Ok(registry) => SourceProbe {
            location,
            resolved,
            kind,
            reachable: true,
            packages: registry.packages.len(),
            versions: registry.packages.iter().map(|p| p.versions.len()).sum(),
            goes_backwards: current.is_some_and(|have| registry.sequence < have),
            sequence: Some(registry.sequence),
            generated_at: Some(registry.generated_at.clone()),
            expires: registry.expires.clone(),
            current_sequence: current,
            error: None,
            hint_key: None,
        },
        Err(e) => SourceProbe {
            location,
            resolved,
            kind,
            reachable: false,
            packages: 0,
            versions: 0,
            sequence: None,
            generated_at: None,
            expires: None,
            current_sequence: current,
            goes_backwards: false,
            error: Some(e.message.clone()),
            hint_key: e.hint_key.map(str::to_string),
        },
    })
}

/// Write a catalogue and every package into one directory, for a machine that
/// has no network.
///
/// The reading half has been shipped since `LocalSource`:
/// `market.offlineBundle` points at a directory and everything is read from it
/// with the same verification as from the network. Nothing could **write** one,
/// so the only way to get a bundle was to clone the packages repository and
/// hope its layout was the layout the client reads — which is not an install
/// path, it is a guess that happens to work.
///
/// The source is the remembered one rather than an argument: a bundle is a copy
/// of the catalogue this machine is actually using, and letting a caller name a
/// different source here would produce a bundle whose contents nobody on this
/// machine has ever verified.
///
/// Blocking, for the reason the refresh is: an HTTPS source blocks on the
/// runtime handle and cannot do that from a runtime thread.
#[tauri::command]
pub async fn market_bundle(
    state: State<'_, AppState>,
    destination: String,
) -> Result<crate::market::Bundled> {
    let root = state.root()?;
    let Some(reference) = crate::market::remembered(&root)? else {
        return Err(Error::new(
            Code::NotFound,
            "no source is remembered — refresh the catalogue first",
        ));
    };

    let dest = std::path::PathBuf::from(&destination);
    let out = tauri::async_runtime::spawn_blocking(move || -> Result<crate::market::Bundled> {
        let source = crate::market::open(&root, &reference)?;
        crate::market::bundle(source.as_ref(), &dest)
    })
    .await
    .map_err(|e| {
        Error::new(
            Code::IoError,
            format!("the bundle could not be written: {e}"),
        )
    })?;

    // Into the audit trail, on the same terms as every other writing command:
    // the log answers "what happened to this machine", and "somebody copied the
    // whole catalogue onto a removable disk" is part of that answer. Recorded
    // for the failure too — a bundle that was attempted and refused is the
    // interesting half.
    crate::audit::record(
        "market_bundle",
        &destination,
        crate::audit::Outcome::from(out.is_ok()),
    );

    out
}
