use super::*;

#[tauri::command]
pub fn release_plan(
    state: State<'_, AppState>,
    name: String,
    tag: Option<String>,
) -> Result<crate::release::Plan> {
    crate::release::plan(&state.root()?, &name, tag)
}

/// The result of a build: the plan that produced it, and what the image was
/// found to contain.
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReleaseResult {
    pub plan: crate::release::Plan,
    pub verification: crate::release::Verification,
}

/// Build it, then open the image and check the two things that matter.
///
/// The verification is not optional and not a separate button. This feature's
/// safety property — no `.env`, no active debugger — is exactly the kind that
/// is easy to state in a Dockerfile and quietly wrong in the result, and the
/// method this project keeps finding those with is asking the running thing.
#[tauri::command]
pub async fn release_build(
    app: AppHandle,
    state: State<'_, AppState>,
    name: String,
    tag: Option<String>,
) -> Result<ReleaseResult> {
    let root = state.root()?;
    let _busy = state.inflight.acquire("release")?;

    let plan = crate::release::plan(&root, &name, tag)?;
    let context = workspace::project_dir(&root, &name)?;
    let operation_id = events::next_operation_id("release");

    app_events::emit(
        &app,
        "build:start",
        serde_json::json!({ "project": name, "operationId": operation_id, "tag": plan.tag }),
    );

    match plan.strategy {
        crate::release::Strategy::Layer => {
            let dockerfile = crate::release::write(&root, &name, &plan)?;
            let argv = crate::release::build_argv(&context, &dockerfile, &plan.tag);

            runner::run_operation(
                &app_events::sink(&app),
                runner::Operation::docker(
                    &operation_id,
                    &name,
                    ("build:progress", "build:success"),
                    &argv,
                    &root,
                ),
            )
            .await?;
        }
        crate::release::Strategy::Retag => {
            // Nothing to add: the node image already carries the code and the
            // build. Rebuilding from it would replace a Linux `node_modules`
            // with whatever the host has.
            let argv = vec!["tag".to_string(), plan.base_image.clone(), plan.tag.clone()];
            runner::run_operation(
                &app_events::sink(&app),
                runner::Operation::docker(
                    &operation_id,
                    &name,
                    ("build:progress", "build:success"),
                    &argv,
                    &root,
                ),
            )
            .await?;
        }
    }

    let verification = crate::release::verify(&plan.tag, &plan.runtime).await?;
    Ok(ReleaseResult { plan, verification })
}

/// Whether a built image may be pushed.
///
/// Verification is re-run rather than remembered from the build. It is a
/// question about an image that is on this machine now, and the answer between
/// the build and the push is exactly the interval in which somebody could have
/// retagged something else onto the name.
#[tauri::command]
pub async fn release_push_plan(
    state: State<'_, AppState>,
    name: String,
    tag: Option<String>,
) -> Result<crate::release::PushPlan> {
    let root = state.root()?;
    let plan = crate::release::plan(&root, &name, tag)?;
    let verification = crate::release::verify(&plan.tag, &plan.runtime).await.ok();
    Ok(crate::release::push_plan(&plan.tag, verification.as_ref()))
}

/// Push it, refusing again on the way out.
#[tauri::command]
pub async fn release_push(
    app: AppHandle,
    state: State<'_, AppState>,
    name: String,
    tag: Option<String>,
) -> Result<crate::release::PushPlan> {
    let root = state.root()?;
    let _busy = state.inflight.acquire("release")?;

    let plan = crate::release::plan(&root, &name, tag.clone())?;
    let verification = crate::release::verify(&plan.tag, &plan.runtime).await.ok();
    // Re-checked here rather than trusting the plan the caller was shown: that
    // plan crossed the IPC boundary and came back, and a check that only runs
    // on the way out is not a check.
    let push = crate::release::push_plan(&plan.tag, verification.as_ref());
    if !push.possible {
        return Err(Error::new(
            Code::Forbidden,
            push.refused
                .unwrap_or_else(|| "this image may not be pushed".into()),
        ));
    }

    let operation_id = events::next_operation_id("push");
    runner::run_operation(
        &app_events::sink(&app),
        runner::Operation::docker(
            &operation_id,
            &name,
            ("build:progress", "build:success"),
            &crate::release::push_argv(&plan.tag),
            &root,
        ),
    )
    .await?;

    Ok(push)
}

/// A compose file for running the built image somewhere else.
///
/// Returned as text rather than written to a path the caller names. Where a
/// deployment recipe belongs is the user's decision — a repository, a server, a
/// paste — and a command that wrote it somewhere would be this app guessing.
#[tauri::command]
pub fn release_recipe(
    state: State<'_, AppState>,
    name: String,
    tag: Option<String>,
) -> Result<String> {
    let root = state.root()?;
    let plan = crate::release::plan(&root, &name, tag)?;
    let dir = workspace::project_dir(&root, &name)?;
    let manifest = manifest::read(&dir.join("stackvo.json"), &name)?;

    // The port the project actually answers on, per runtime. A recipe that
    // published the wrong one is a deployment that starts and serves nothing.
    let port = manifest
        .node
        .as_ref()
        .map(|n| n.port)
        .or_else(|| manifest.lang.as_ref().map(|l| l.port))
        .unwrap_or(80);

    // Named from the project's own `.env`, not from the workspace's: the
    // workspace file holds this machine's stack, and half of it is credentials
    // for containers that are not going anywhere.
    let env_keys = project_env_keys(&dir);

    Ok(crate::release::recipe(&name, &plan.tag, port, &env_keys))
}

/// The variable *names* a project's own `.env` files use.
///
/// Names only, and read rather than copied — the whole point of the recipe is
/// that it carries no values. A project with no `.env` yields nothing, which is
/// a recipe with no `environment:` block rather than an error.
fn project_env_keys(dir: &std::path::Path) -> Vec<String> {
    let mut keys = std::collections::BTreeSet::new();
    let Ok(entries) = std::fs::read_dir(dir) else {
        return Vec::new();
    };

    for entry in entries.flatten() {
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if !name.starts_with(".env") || name.ends_with(".bak") {
            continue;
        }
        let Ok(text) = std::fs::read_to_string(entry.path()) else {
            continue;
        };
        for (key, _) in crate::config::assignments(&text) {
            if !key.is_empty()
                && key
                    .chars()
                    .all(|c| c.is_ascii_uppercase() || c.is_ascii_digit() || c == '_')
            {
                keys.insert(key.to_string());
            }
        }
    }
    keys.into_iter().collect()
}

/// Write a built image out as a tarball. Returns its size.
#[tauri::command]
pub async fn release_save(
    state: State<'_, AppState>,
    name: String,
    tag: Option<String>,
    path: String,
) -> Result<u64> {
    let root = state.root()?;
    let plan = crate::release::plan(&root, &name, tag)?;
    crate::release::save(&plan.tag, std::path::Path::new(&path)).await
}

/// Read a tarball back in. Returns the image names the daemon adopted.
///
/// No workspace and no project name: a bundle is loaded on the machine that
/// received it, which is precisely the machine that may have neither.
#[tauri::command]
pub async fn release_load(path: String) -> Result<Vec<String>> {
    let loaded = crate::release::load(std::path::Path::new(&path)).await;

    // What landed, by name, because that is the part a bundle's file name does
    // not tell anyone — and installing an image from elsewhere is the act this
    // trail exists for.
    crate::audit::record_with(
        "release_load",
        &path,
        match &loaded {
            Ok(_) => crate::audit::Outcome::Ok,
            Err(_) => crate::audit::Outcome::Failed,
        },
        loaded.as_ref().ok().map(|images| images.join(", ")),
    );
    loaded
}
