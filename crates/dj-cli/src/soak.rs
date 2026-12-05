//! `dj soak`: hours of randomized commands against the live session on a virtual clock.

use std::path::PathBuf;
use std::process::ExitCode;
use std::time::Instant;

use anyhow::Context;
use clap::Args;
use dj_core::ids::TrackId;
use dj_engine::{AudioOutput, MockOutput, live, prepare};
use dj_planner::{PlanTrack, Planner};
use dj_server::{Command, CommandKind, Session};

use crate::analyze::{Common, load_config};
use crate::library::{MediaCache, tracks};

/// `dj soak`.
#[derive(Debug, Args)]
pub(crate) struct SoakArgs {
    /// Folder of audio files.
    pub(crate) dir: PathBuf,
    #[command(flatten)]
    pub(crate) common: Common,
    /// Hours of set time to simulate.
    #[arg(long, default_value_t = 12.0)]
    pub(crate) hours: f64,
    /// Seed of the command generator.
    #[arg(long, default_value_t = 1)]
    pub(crate) seed: u64,
    /// Longest gap between commands, in seconds of set time.
    #[arg(long, default_value_t = 60.0)]
    pub(crate) max_gap: f64,
    /// Analysis worker processes (default: from config).
    #[arg(long)]
    pub(crate) workers: Option<usize>,
    /// Start on the first `library.start_after_tracks` tracks (in path order) and let the rest
    /// arrive one by one during the set; then take tracks out of the pool and put them back,
    /// as a folder that changes while it plays (PF-03).
    #[arg(long)]
    pub(crate) arrivals: bool,
    /// Afterwards, render the set the soak played (every transition that was over) and
    /// measure each transition against the scorecard, as `dj audit` does: `audit.json` and
    /// `report.html` in this folder (no clips; it names songs, keep it under `target/`).
    /// Prints the summary, and how many of the skips' transitions meet every gate (TX-12).
    /// The whole set is rendered in memory (about 1.4 GB an hour): keep `--hours` short.
    #[arg(long)]
    pub(crate) audit: Option<PathBuf>,
}

/// Device callback size of the simulated output.
const CALLBACK_FRAMES: u32 = 512;

struct Lcg(u64);

impl Lcg {
    fn next(&mut self) -> u64 {
        self.0 = self
            .0
            .wrapping_mul(6_364_136_223_846_793_005)
            .wrapping_add(1_442_695_040_888_963_407);
        self.0 >> 33
    }
}

#[allow(clippy::print_stdout)] // progress and the verdict are the command's output
pub(crate) fn run(args: SoakArgs) -> anyhow::Result<ExitCode> {
    let config = load_config(args.common.config.as_deref())?;
    let library = tracks(&args.dir, &args.common, args.workers, &config, false, None)?;
    let ids: Vec<_> = {
        let mut v: Vec<_> = library.paths.keys().copied().collect();
        v.sort();
        v
    };
    let sr = config.engine.sample_rate_hz;
    // In path order, as analysis finishes them.
    let all = library.plan.clone();
    let mut known: Vec<PlanTrack> = if args.arrivals {
        all.iter()
            .take(config.library.start_after_tracks as usize)
            .cloned()
            .collect()
    } else {
        all.clone()
    };
    let mut planner = Planner::new(known.clone(), &config);
    planner.add_mashups(&library.mashups);
    let mut session = Session::new(planner, &config, None).context("starting the session")?;
    session.log_pool(known.iter().map(|t| t.id).collect());
    let mut gone: Vec<TrackId> = Vec::new();
    let mut next_change = u64::from(sr) * 30;
    let mut changes = 0u64;
    let mut cache = MediaCache::new(library.paths.clone(), sr, None);
    let (mut ctl, mut renderer, source) = live(&config.engine);
    let mut device = MockOutput::new(sr, CALLBACK_FRAMES);
    device
        .start(Box::new(source))
        .map_err(|e| anyhow::anyhow!("{e}"))?;
    let total = (args.hours * 3600.0 * f64::from(sr)) as u64;
    let mut rng = Lcg(args.seed);
    let mut next_command = u64::from(sr) * 10;
    let mut commands = 0u64;
    let mut rejected = 0u64;
    let mut max_quiet = 0u64;
    // Where the current quiet run began, and where the longest one began: the set time, and
    // what the session said was playing then.
    let mut quiet_from: Option<(u64, dj_server::SessionStatus)> = None;
    let mut longest: Option<(u64, dj_server::SessionStatus)> = None;
    let mut violations: Vec<String> = Vec::new();
    let mut next_report = 0u64;
    let started = Instant::now();
    let mut seq = 0u64;
    let (mut auditions, mut repaired, mut audition_s) = (0u64, 0u64, 0.0f64);
    let mut refused: Option<dj_core::transition::TransitionSpec> = None;
    while device.status().frames_played < total {
        let status = ctl.status();
        let now = status.rendered;
        if args.arrivals && now >= next_change {
            // The next track arrives; once all have, one leaves (keeping at least four in the
            // pool) or one comes back.
            let (added, removed) = if known.len() < all.len() {
                let t = all[known.len()].clone();
                known.push(t.clone());
                (vec![t.id], Vec::new())
            } else if !gone.is_empty()
                && (rng.next().is_multiple_of(2) || known.len() - gone.len() <= 4)
            {
                (vec![gone.remove(0)], Vec::new())
            } else if known.len() - gone.len() > 4 {
                let t = known[(rng.next() as usize) % known.len()].id;
                if gone.contains(&t) {
                    (Vec::new(), Vec::new())
                } else {
                    gone.push(t);
                    (Vec::new(), vec![t])
                }
            } else {
                (Vec::new(), Vec::new())
            };
            let ack = session.library_changed(known.clone(), added, removed, now);
            changes += 1;
            if !ack.accepted {
                violations.push(format!("pool change refused: {}", ack.message));
            }
            if let Err(e) = session.check() {
                violations.push(format!("{:.1} s: {e}", now as f64 / f64::from(sr)));
            }
            let gap = 20.0 + (rng.next() % 1_000) as f64 / 1_000.0 * 280.0;
            next_change = now + (gap * f64::from(sr)) as u64;
        }
        if now >= next_command {
            seq += 1;
            let track = ids[(rng.next() as usize) % ids.len()];
            let kind = match rng.next() % 6 {
                0 => CommandKind::PlayNext(track),
                1 => CommandKind::PlaySoon {
                    track,
                    within: Some(1 + (rng.next() % 3) as u32),
                },
                2 | 3 => CommandKind::Skip,
                _ => CommandKind::Status,
            };
            let ack = session.command(
                Command {
                    caller: "soak".into(),
                    request_id: format!("soak-{seq}"),
                    idempotency_key: Some(format!("soak-{seq}")),
                    kind,
                },
                now,
            );
            commands += 1;
            rejected += u64::from(!ack.accepted);
            if let Err(e) = session.check() {
                violations.push(format!("{:.1} s: {e}", now as f64 / f64::from(sr)));
            }
            let gap = 2.0 + (rng.next() % 1_000) as f64 / 1_000.0 * (args.max_gap - 2.0).max(0.0);
            next_command = now + (gap * f64::from(sr)) as u64;
        }
        // Each next transition auditioned as live does (TX-04), on the virtual clock: set
        // time waits for it, so every one is settled before its commit point.
        if config.planner.audition.enabled
            && let Some((_, plan, state, chosen, skip)) = session.audition_job(now)
            && refused.as_ref() != Some(&chosen.transition)
        {
            let mut ids: Vec<TrackId> = plan.order().iter().rev().take(2).copied().collect();
            ids.push(chosen.track);
            if let Some((_, why)) = cache.ensure(&ids).into_iter().next() {
                anyhow::bail!("loading a track: {why}");
            }
            let job = crate::audition::Job {
                stems: None,
                mashups: crate::mashup::kept_among(session.planner(), &ids),
                media: ids
                    .iter()
                    .filter_map(|id| cache.media().get(id).map(|b| (*id, b)))
                    .collect(),
                tracks: ids
                    .iter()
                    .filter_map(|id| session.planner().track(*id).cloned())
                    .collect(),
                vocal_lines: ids
                    .iter()
                    .filter_map(|id| library.vocal_lines.get(id).map(|v| (*id, v.clone())))
                    .collect(),
                deadline: Instant::now() + std::time::Duration::from_secs(3600),
                plan,
                state,
                chosen,
                skip,
            };
            let started = Instant::now();
            let chosen_spec = job.chosen.transition.clone();
            match crate::audition::audition(&config, &job) {
                Ok(done) => {
                    auditions += 1;
                    audition_s += started.elapsed().as_secs_f64();
                    repaired += u64::from(done.outcome.repaired());
                    seq += 1;
                    // What the refusal was about, for the report (TX-13).
                    let about = format!(
                        "{:.1} s, {}: {} predicted, {} chosen",
                        now as f64 / f64::from(sr),
                        if job.skip.is_some() {
                            "skip"
                        } else {
                            "planned"
                        },
                        done.result.predicted.variant(),
                        done.result.plays.variant()
                    );
                    let ack = session.command(
                        Command {
                            caller: "audition".into(),
                            request_id: format!("audition-{seq}"),
                            idempotency_key: None,
                            kind: CommandKind::Auditioned(Box::new(done.result)),
                        },
                        now,
                    );
                    if !ack.accepted {
                        // Once: it plays as predicted (as live, where a pick is handed over once).
                        println!("audition refused: {} ({about})", ack.message);
                        violations.push(format!("audition refused: {} ({about})", ack.message));
                        refused = Some(chosen_spec);
                    }
                    if let Err(e) = session.check() {
                        violations.push(format!("{:.1} s: {e}", now as f64 / f64::from(sr)));
                    }
                }
                Err(e) => {
                    violations.push(format!("audition: {e}"));
                    refused = Some(chosen_spec);
                }
            }
        }
        if let Some(t) = session.update(now, status.quiet_samples) {
            // The soak's library never changes: any unreadable track is a fault.
            if let Some((_, why)) = cache.ensure(&session.wanted(now)).into_iter().next() {
                anyhow::bail!("loading a track: {why}");
            }
            let prepared = prepare(&config.engine, t, cache.media())?;
            if ctl.send(prepared).is_err() {
                violations.push("timeline queue full".into());
            }
        }
        ctl.collect();
        renderer.pump();
        device.callback();
        let quiet = ctl.status().quiet_samples;
        if quiet == 0 {
            quiet_from = None;
        } else if quiet_from.is_none() {
            let at = ctl.status().rendered.saturating_sub(quiet);
            quiet_from = Some((at, session.status(at)));
        }
        if device.status().frames_played > u64::from(sr) && quiet > max_quiet {
            max_quiet = quiet;
            longest.clone_from(&quiet_from);
        }
        if now >= next_report {
            println!(
                "{:>5.2} h  {} commands  {} auditioned  {} xruns  {} resyncs  revision {}",
                now as f64 / f64::from(sr) / 3600.0,
                commands,
                auditions,
                status.xruns,
                status.resyncs,
                status.revision
            );
            next_report = now + u64::from(sr) * 1800;
        }
    }
    let status = ctl.status();
    let errors = session.status(status.rendered).errors;
    let dead_air = (config.engine.output.dead_air_max_s * f64::from(sr)) as u64;
    println!(
        "soak: {:.2} h of set time in {:.0} s; {} commands ({} rejected), {} pool changes, {} tracks, xruns {}, resyncs {}, plan errors {}, longest quiet {:.2} s",
        args.hours,
        started.elapsed().as_secs_f64(),
        commands,
        rejected,
        changes,
        session.plan().order().len(),
        status.xruns,
        status.resyncs,
        errors,
        max_quiet as f64 / f64::from(sr)
    );
    if auditions > 0 {
        println!("  auditioned {auditions} transitions ({repaired} repaired) in {audition_s:.0} s");
    }
    let ok = violations.is_empty()
        && status.xruns == 0
        && status.resyncs == 0
        && errors == 0
        && max_quiet < dead_air;
    if let Some((at, st)) = &longest {
        let name = |t: &TrackId| {
            library
                .paths
                .get(t)
                .and_then(|p| p.file_name())
                .map_or_else(|| format!("{t:?}"), |n| n.to_string_lossy().into_owned())
        };
        println!(
            "  longest quiet from {:.1} s: {} at {}{}{}",
            *at as f64 / f64::from(sr),
            name(&st.current),
            st.position_s
                .map_or_else(|| "(not started)".into(), |p| format!("{p:.1} s")),
            st.transition
                .as_ref()
                .map_or_else(String::new, |(k, from, to, end)| format!(
                    "; in a {k:?} from {} to {}, out at {end:.1} s",
                    name(from),
                    name(to)
                )),
            st.pending_skip
                .as_ref()
                .map_or_else(String::new, |(k, to, start, ..)| format!(
                    "; a skip pending: {k:?} into {} at {start:.1} s",
                    name(to)
                )),
        );
    }
    for v in violations.iter().take(10) {
        println!("  violation: {v}");
    }
    if let Some(out) = &args.audit {
        audit_played(&config, &session, &library, status.rendered, out)?;
    }
    for (cause, n) in session.error_causes() {
        println!("  plan error \u{d7}{n}: {cause}");
    }
    println!("{}", if ok { "PASS" } else { "FAIL" });
    Ok(if ok {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}

/// Renders the transitions the soak played to their end (up to output sample `now`) and
/// measures each against the scorecard (TX-12: skips at random moments pass the gates).
#[allow(clippy::print_stdout)] // the summary is the command's output
fn audit_played(
    config: &dj_core::config::Config,
    session: &Session,
    library: &crate::library::Tracks,
    now: u64,
    out: &std::path::Path,
) -> anyhow::Result<()> {
    use std::collections::HashMap;
    use std::sync::Arc;

    use dj_server::record::Cause;

    let sr = config.engine.sample_rate_hz;
    let now_s = now as f64 / f64::from(sr);
    let over = session
        .compiled()
        .transitions
        .iter()
        .take_while(|t| t.end_s <= now_s)
        .count();
    let mut plan = session.plan().clone();
    plan.steps.truncate(over);
    let compiled = dj_planner::compile(session.planner(), &plan, config)
        .context("compiling the set the soak played")?;
    let analyses: HashMap<TrackId, Arc<dj_core::analysis::TrackAnalysis>> = library
        .plan
        .iter()
        .filter_map(|t| t.analysis().map(|a| (t.id, a)))
        .collect();
    let names: HashMap<TrackId, String> = library
        .plan
        .iter()
        .map(|t| (t.id, library.name(t.id)))
        .collect();
    let decoder = dj_analysis::decode::file_decoder().clone();
    let mut load = |id: TrackId| -> Result<Arc<dj_engine::TrackBuffer>, dj_engine::EngineError> {
        let path = library
            .paths
            .get(&id)
            .ok_or_else(|| dj_engine::EngineError::Load(format!("no file for track {id}")))?;
        dj_engine::TrackBuffer::load(&decoder, path, sr).map(Arc::new)
    };
    let notes: Vec<_> = (0..over)
        .map(|i| session.audition_note(i).cloned())
        .collect();
    let extras = dj_audit::AuditExtras {
        specs: plan.steps.iter().map(|s| s.transition.clone()).collect(),
        vocal_lines: library.vocal_lines.clone(),
        // Per transition or not at all: the extras are read by index.
        auditions: if notes.iter().all(Option::is_some) {
            notes.into_iter().flatten().collect()
        } else {
            Vec::new()
        },
        ..Default::default()
    };
    std::fs::create_dir_all(out).with_context(|| format!("creating {}", out.display()))?;
    let audit = dj_audit::audit(
        config, &compiled, &analyses, &names, &mut load, None, &extras,
    )?;
    dj_audit::report::write(
        &audit,
        out,
        &format!("Soak audit: {over} transitions, skips at random moments"),
    )?;
    let mut summary = dj_audit::report::summarize_transitions(&audit.transitions);
    summary.sets = dj_audit::report::summarize_sets(std::slice::from_ref(&audit.set));
    print!("{}", dj_audit::report::summary_text(&summary));
    // The skips' transitions on their own: pressed, pressed again ("sooner": within two bars,
    // so not always on a phrase), or the dead-air guard's.
    let of = |cause: Cause| -> Vec<&dj_audit::AuditTransition> {
        audit
            .transitions
            .iter()
            .filter(|t| session.cause(t.index) == cause)
            .collect()
    };
    let (first, sooner, dead) = (of(Cause::Skip), of(Cause::Sooner), of(Cause::DeadAir));
    let count = |v: &[&dj_audit::AuditTransition]| {
        v.iter().filter(|t| t.scorecard.failures.is_empty()).count()
    };
    println!(
        "skips: {} of {} transitions meet every gate (pressed {} of {}, sooner {} of {}, dead air {} of {}; all: {} of {})",
        count(&first) + count(&sooner) + count(&dead),
        first.len() + sooner.len() + dead.len(),
        count(&first),
        first.len(),
        count(&sooner),
        sooner.len(),
        count(&dead),
        dead.len(),
        audit
            .transitions
            .iter()
            .filter(|t| t.scorecard.failures.is_empty())
            .count(),
        audit.transitions.len()
    );
    for t in audit.transitions.iter().filter(|t| {
        matches!(
            session.cause(t.index),
            Cause::Skip | Cause::Sooner | Cause::DeadAir
        ) && !t.scorecard.failures.is_empty()
    }) {
        // What came next, when it began before the incoming song had a bar to itself: an
        // entry is measured over the bar after the transition.
        let next = audit
            .transitions
            .get(t.index + 1)
            .filter(|n| n.start_s < t.end_s + 2.0)
            .map_or_else(String::new, |n| {
                format!(
                    " (the next transition, {:?}, began {:.1} s after it)",
                    session.cause(n.index),
                    n.start_s - t.end_s
                )
            });
        println!(
            "  {:?} {} ({:?}): {}{next}",
            session.cause(t.index),
            t.index + 1,
            t.template,
            t.scorecard.failures.join("; ")
        );
    }
    println!("audit: {}", out.join("report.html").display());
    Ok(())
}
