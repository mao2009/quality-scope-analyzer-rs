//! `quality-scope` command-line interface.
//!
//! Exit codes (documented in README.md):
//! - 0: PASS or CONVERGENCE_ELIGIBLE
//! - 1: SCOPE_VIOLATION, EVIDENCE_MISSING, EVIDENCE_STALE or ACCEPTANCE_FAILED
//! - 2: INVALID_INPUT (contract, Git, evidence or approval could not be read)
//! - 3: APPROVAL_REQUIRED or APPROVAL_STALE
//!
//! See `docs/trust-boundary.md`: this CLI checks consistency. It cannot
//! authenticate an approver, and it cannot stop an AI agent from running.

use std::path::{Path, PathBuf};
use std::process::ExitCode;

use clap::{Parser, Subcommand, ValueEnum};
use quality_scope_adapter_git::{GitError, GitRepository};
use quality_scope_analyzer::approval::{Approval, ApprovalError};
use quality_scope_analyzer::convergence::{
    attach_convergence, ConvergenceInputs, ConvergenceRecord, FreezeInput, PreviousReport,
};
use quality_scope_analyzer::evidence::{Evidence, EvidenceError};
use quality_scope_analyzer::report::{
    contract_info, CommandKind, ContractInfo, Report, TargetInfo,
};
use quality_scope_analyzer::{
    check, check_with_candidate, converge, converge_with_candidate, rules, Request,
};
use quality_scope_contract::{Contract, ContractError, LoadedContract};

const APPROVAL_SCHEMA_VERSION: u32 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
enum Format {
    Human,
    Json,
}

#[derive(Debug, Parser)]
#[command(
    name = "quality-scope",
    version,
    about = "Deterministic development scope, change budget and convergence checks"
)]
struct Cli {
    /// Development contract (TOML).
    #[arg(
        long,
        global = true,
        default_value = "quality-scope.toml",
        value_name = "PATH"
    )]
    contract: PathBuf,
    /// Repository to inspect.
    #[arg(long, global = true, default_value = ".", value_name = "PATH")]
    repo: PathBuf,
    /// Output format.
    #[arg(long, global = true, value_enum, default_value_t = Format::Human)]
    format: Format,
    #[command(subcommand)]
    command: Commands,
}

#[derive(Debug, Subcommand)]
enum Commands {
    /// Check changed paths, dependency manifests and budgets.
    Check {
        /// Base commit (everything after this commit is the change).
        #[arg(long)]
        base: String,
        /// Candidate HEAD commit.
        #[arg(long)]
        head: String,
        /// Trusted contract to evaluate under and compare the candidate
        /// contract against. The candidate contract is never the policy when
        /// this is supplied.
        #[arg(long, value_name = "PATH")]
        trusted_contract: Option<PathBuf>,
        /// Treat changes after this revision as post-freeze changes (enables
        /// the freeze even when the contract does not).
        #[arg(long, value_name = "REV")]
        freeze_since: Option<String>,
    },
    Converge {
        #[arg(long)]
        base: String,
        #[arg(long)]
        head: String,
        /// Machine-readable check evidence for this HEAD and contract.
        #[arg(long)]
        evidence: Option<PathBuf>,
        /// Approval record for this HEAD and contract.
        #[arg(long)]
        approval: Option<PathBuf>,
        /// Trusted contract to evaluate under and compare the candidate
        /// contract against. The candidate contract is never the policy when
        /// this is supplied.
        #[arg(long, value_name = "PATH")]
        trusted_contract: Option<PathBuf>,
        /// Previous machine-readable report, oldest first. Repeat for each
        /// round.
        #[arg(long = "previous-report", value_name = "PATH")]
        previous_reports: Vec<PathBuf>,
        /// Follow-up transfers and owner-approved residual risks.
        #[arg(long, value_name = "PATH")]
        convergence_record: Option<PathBuf>,
        /// HEAD the final independent review was performed on.
        #[arg(long, value_name = "REV")]
        final_review_head: Option<String>,
        /// Treat changes after this revision as post-freeze changes (enables
        /// the freeze even when the contract does not).
        #[arg(long, value_name = "REV")]
        freeze_since: Option<String>,
    },
    Contract {
        #[command(subcommand)]
        command: ContractCommand,
    },
    /// Emit an approval record.
    ///
    /// The record is UNAUTHENTICATED: it proves nothing by itself. Only an
    /// external approval system can authenticate the approver.
    Approve {
        #[arg(long)]
        head: String,
        #[arg(long)]
        approved_by: String,
        #[arg(long)]
        approved_at: Option<String>,
    },
}

#[derive(Debug, Subcommand)]
enum ContractCommand {
    /// Parse and validate the contract.
    Validate,
    /// Print the SHA-256 digest of the contract file.
    Digest,
}

/// How a CLI freeze start relates to the trusted contract's freeze start.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FreezeStartRelation {
    /// Both commits are ancestors of each other: the same commit.
    Same,
    /// The CLI start is earlier, so it covers more history.
    Stricter,
    /// The CLI start is later, so it skips part of the freeze period.
    Relaxed,
    /// The commits are not on one line of history.
    Incomparable,
}

fn classify_freeze_start(cli_is_ancestor: bool, trusted_is_ancestor: bool) -> FreezeStartRelation {
    match (cli_is_ancestor, trusted_is_ancestor) {
        (true, true) => FreezeStartRelation::Same,
        (true, false) => FreezeStartRelation::Stricter,
        (false, true) => FreezeStartRelation::Relaxed,
        (false, false) => FreezeStartRelation::Incomparable,
    }
}

#[derive(Debug, Default)]
struct HistoryOptions {
    previous_reports: Vec<PathBuf>,
    convergence_record: Option<PathBuf>,
    final_review_head: Option<String>,
    freeze_since: Option<String>,
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    ExitCode::from(run(cli) as u8)
}

fn run(cli: Cli) -> i32 {
    match &cli.command {
        Commands::Check {
            base,
            head,
            trusted_contract,
            freeze_since,
        } => run_scope(
            &cli,
            CommandKind::Check,
            base,
            head,
            None,
            None,
            trusted_contract.as_deref(),
            &HistoryOptions {
                freeze_since: freeze_since.clone(),
                ..HistoryOptions::default()
            },
        ),
        Commands::Converge {
            base,
            head,
            evidence,
            approval,
            trusted_contract,
            previous_reports,
            convergence_record,
            final_review_head,
            freeze_since,
        } => run_scope(
            &cli,
            CommandKind::Converge,
            base,
            head,
            evidence.as_deref(),
            approval.as_deref(),
            trusted_contract.as_deref(),
            &HistoryOptions {
                previous_reports: previous_reports.clone(),
                convergence_record: convergence_record.clone(),
                final_review_head: final_review_head.clone(),
                freeze_since: freeze_since.clone(),
            },
        ),
        Commands::Contract { command } => run_contract(&cli, command),
        Commands::Approve {
            head,
            approved_by,
            approved_at,
        } => run_approve(&cli, head, approved_by, approved_at.as_deref()),
    }
}

#[allow(clippy::too_many_arguments)]
fn run_scope(
    cli: &Cli,
    command: CommandKind,
    base: &str,
    head: &str,
    evidence_path: Option<&Path>,
    approval_path: Option<&Path>,
    trusted_contract_path: Option<&Path>,
    history: &HistoryOptions,
) -> i32 {
    let contract_display = cli.contract.display().to_string();
    let loaded = match Contract::load(&cli.contract) {
        Ok(loaded) => loaded,
        Err(err) => {
            let (rule, message) = contract_error(&err);
            let report = Report::invalid_input(
                command,
                ContractInfo::unloaded(&contract_display),
                TargetInfo::requested(base),
                TargetInfo::requested(head),
                rule,
                message,
            );
            return emit(&report, cli.format);
        }
    };
    // A trusted contract is the evaluation policy; the candidate contract is
    // only compared against it. An unreadable trusted contract is never a
    // success.
    let trusted = match trusted_contract_path {
        None => None,
        Some(path) => match Contract::load(path) {
            Ok(trusted) => Some(trusted),
            Err(err) => {
                let (rule, message) = contract_error(&err);
                let report = Report::invalid_input(
                    command,
                    ContractInfo::unloaded(&path.display().to_string()),
                    TargetInfo::requested(base),
                    TargetInfo::requested(head),
                    rule,
                    format!("trusted contract: {message}"),
                );
                return emit(&report, cli.format);
            }
        },
    };
    let policy = trusted.as_ref().unwrap_or(&loaded);
    let info = loaded_info(policy);
    let repo = match GitRepository::discover(&cli.repo) {
        Ok(repo) => repo,
        Err(err) => {
            return emit(
                &Report::invalid_input(
                    command,
                    info,
                    TargetInfo::requested(base),
                    TargetInfo::requested(head),
                    rules::GIT_ERROR,
                    err.to_string(),
                ),
                cli.format,
            )
        }
    };
    let base_sha = match repo.resolve_commit(base) {
        Ok(sha) => sha,
        Err(err) => return emit_git_error(cli, command, info, base, head, None, None, &err),
    };
    let head_sha = match repo.resolve_commit(head) {
        Ok(sha) => sha,
        Err(err) => {
            return emit_git_error(cli, command, info, base, head, Some(&base_sha), None, &err)
        }
    };
    let changes = match repo.diff(&base_sha, &head_sha) {
        Ok(changes) => changes,
        Err(err) => {
            return emit_git_error(
                cli,
                command,
                info,
                base,
                head,
                Some(&base_sha),
                Some(&head_sha),
                &err,
            )
        }
    };

    let evidence = match evidence_path {
        None => None,
        Some(path) => match Evidence::load(path) {
            Ok(evidence) => Some(evidence),
            Err(err) => {
                return emit(
                    &Report::invalid_input(
                        command,
                        info,
                        TargetInfo::resolved(base, &base_sha),
                        TargetInfo::resolved(head, &head_sha),
                        rules::EVIDENCE_INVALID,
                        evidence_error(&err),
                    ),
                    cli.format,
                )
            }
        },
    };
    let approval = match approval_path {
        None => None,
        Some(path) => match Approval::load(path) {
            Ok(approval) => Some(approval),
            Err(err) => {
                return emit(
                    &Report::invalid_input(
                        command,
                        info,
                        TargetInfo::resolved(base, &base_sha),
                        TargetInfo::resolved(head, &head_sha),
                        rules::APPROVAL_INVALID,
                        approval_error(&err),
                    ),
                    cli.format,
                )
            }
        },
    };

    let previous_reports = match history
        .previous_reports
        .iter()
        .map(PreviousReport::load)
        .collect::<Result<Vec<_>, _>>()
    {
        Ok(reports) => reports,
        Err(err) => {
            return emit(
                &Report::invalid_input(
                    command,
                    info,
                    TargetInfo::resolved(base, &base_sha),
                    TargetInfo::resolved(head, &head_sha),
                    rules::CONVERGENCE_HISTORY_INVALID,
                    err.to_string(),
                ),
                cli.format,
            )
        }
    };
    let record = match history.convergence_record.as_deref() {
        None => None,
        Some(path) => match ConvergenceRecord::load(path) {
            Ok(record) => Some(record),
            Err(err) => {
                return emit(
                    &Report::invalid_input(
                        command,
                        info,
                        TargetInfo::resolved(base, &base_sha),
                        TargetInfo::resolved(head, &head_sha),
                        rules::CONVERGENCE_RECORD_INVALID,
                        err.to_string(),
                    ),
                    cli.format,
                )
            }
        },
    };
    let final_review_head = match history.final_review_head.as_deref() {
        None => None,
        Some(rev) => match repo.resolve_commit(rev) {
            Ok(sha) => Some(sha),
            Err(err) => {
                return emit_git_error(
                    cli,
                    command,
                    info,
                    base,
                    head,
                    Some(&base_sha),
                    Some(&head_sha),
                    &err,
                )
            }
        },
    };

    // Freeze scope is evaluated against the changes after the freeze start,
    // through the same read-only Git adapter.
    let freeze_enabled = history.freeze_since.is_some() || policy.contract.freeze.enabled;
    let mut freeze_since_resolved: Option<String> = None;
    let mut freeze_changes = None;
    if freeze_enabled {
        let mut since_rev = history
            .freeze_since
            .clone()
            .or_else(|| policy.contract.freeze.since.clone());

        // A CLI freeze start must never relax a freeze period declared by the
        // trusted contract. Same commit or an ancestor (earlier, stricter) is
        // allowed; a descendant or an unrelated commit is rejected.
        if let (Some(cli_rev), true) = (
            history.freeze_since.as_deref(),
            policy.contract.freeze.enabled,
        ) {
            let trusted_rev = policy
                .contract
                .freeze
                .since
                .clone()
                .unwrap_or_else(|| base_sha.clone());
            let cli_sha = match repo.resolve_commit(cli_rev) {
                Ok(sha) => sha,
                Err(err) => {
                    return emit_git_error(
                        cli,
                        command,
                        info,
                        base,
                        head,
                        Some(&base_sha),
                        Some(&head_sha),
                        &err,
                    )
                }
            };
            let trusted_sha = match repo.resolve_commit(&trusted_rev) {
                Ok(sha) => sha,
                Err(err) => {
                    return emit_git_error(
                        cli,
                        command,
                        info,
                        base,
                        head,
                        Some(&base_sha),
                        Some(&head_sha),
                        &err,
                    )
                }
            };
            let cli_is_ancestor = match repo.is_ancestor(&cli_sha, &trusted_sha) {
                Ok(value) => value,
                Err(err) => {
                    return emit_git_error(
                        cli,
                        command,
                        info,
                        base,
                        head,
                        Some(&base_sha),
                        Some(&head_sha),
                        &err,
                    )
                }
            };
            let trusted_is_ancestor = match repo.is_ancestor(&trusted_sha, &cli_sha) {
                Ok(value) => value,
                Err(err) => {
                    return emit_git_error(
                        cli,
                        command,
                        info,
                        base,
                        head,
                        Some(&base_sha),
                        Some(&head_sha),
                        &err,
                    )
                }
            };
            match classify_freeze_start(cli_is_ancestor, trusted_is_ancestor) {
                FreezeStartRelation::Same | FreezeStartRelation::Stricter => {
                    since_rev = Some(cli_sha);
                }
                relation => {
                    let relation = match relation {
                        FreezeStartRelation::Relaxed => "a descendant (later, weaker) start",
                        FreezeStartRelation::Incomparable => "an unrelated start",
                        FreezeStartRelation::Same | FreezeStartRelation::Stricter => {
                            unreachable!("handled above")
                        }
                    };
                    return emit(
                        &Report::invalid_input(
                            command,
                            info,
                            TargetInfo::resolved(base, &base_sha),
                            TargetInfo::resolved(head, &head_sha),
                            rules::FREEZE_START_RELAXED,
                            format!(
                                "--freeze-since {cli_sha} is {relation} than the trusted freeze start {trusted_sha}; a CLI freeze start must not relax the trusted freeze"
                            ),
                        ),
                        cli.format,
                    );
                }
            }
        }

        match since_rev {
            Some(rev) => {
                let since_sha = match repo.resolve_commit(&rev) {
                    Ok(sha) => sha,
                    Err(err) => {
                        return emit_git_error(
                            cli,
                            command,
                            info,
                            base,
                            head,
                            Some(&base_sha),
                            Some(&head_sha),
                            &err,
                        )
                    }
                };
                match repo.diff(&since_sha, &head_sha) {
                    Ok(freeze) => {
                        freeze_since_resolved = Some(since_sha);
                        freeze_changes = Some(freeze);
                    }
                    Err(err) => {
                        return emit_git_error(
                            cli,
                            command,
                            info,
                            base,
                            head,
                            Some(&base_sha),
                            Some(&head_sha),
                            &err,
                        )
                    }
                }
            }
            None => freeze_changes = Some(changes.clone()),
        }
    }

    let request = Request {
        contract: &policy.contract,
        contract_path: policy.path.display().to_string(),
        contract_digest: policy.digest.clone(),
        base_requested: base.to_string(),
        head_requested: head.to_string(),
        changes: &changes,
    };
    let has_trusted = trusted.is_some();
    let mut report = match (command, has_trusted) {
        (CommandKind::Check, false) => check(&request),
        (CommandKind::Converge, false) => converge(&request, evidence.as_ref(), approval.as_ref()),
        (CommandKind::Check, true) => {
            check_with_candidate(&request, &loaded.contract, &contract_display)
        }
        (CommandKind::Converge, true) => converge_with_candidate(
            &request,
            evidence.as_ref(),
            approval.as_ref(),
            &loaded.contract,
            &contract_display,
        ),
    };

    if command == CommandKind::Converge || freeze_changes.is_some() {
        let freeze_input = freeze_changes.as_ref().map(|changes| FreezeInput {
            since: freeze_since_resolved.clone(),
            changes,
        });
        let inputs = ConvergenceInputs {
            previous_reports: &previous_reports,
            record: record.as_ref(),
            final_review_head: final_review_head.as_deref(),
            freeze: freeze_input,
        };
        attach_convergence(&mut report, &policy.contract, &inputs);
    }
    emit(&report, cli.format)
}

#[allow(clippy::too_many_arguments)]
fn emit_git_error(
    cli: &Cli,
    command: CommandKind,
    info: ContractInfo,
    base: &str,
    head: &str,
    base_sha: Option<&str>,
    head_sha: Option<&str>,
    err: &GitError,
) -> i32 {
    let rule = match err {
        GitError::CommitNotFound { .. } => rules::GIT_COMMIT_NOT_FOUND,
        GitError::MalformedDiff(_) | GitError::NonUtf8(_) => rules::GIT_MALFORMED_DIFF,
        GitError::RepositoryNotFound { .. } | GitError::CommandFailed { .. } => rules::GIT_ERROR,
    };
    let report = Report::invalid_input(
        command,
        info,
        target(base, base_sha),
        target(head, head_sha),
        rule,
        err.to_string(),
    );
    emit(&report, cli.format)
}

fn target(rev: &str, resolved: Option<&str>) -> TargetInfo {
    match resolved {
        Some(sha) => TargetInfo::resolved(rev, sha),
        None => TargetInfo::requested(rev),
    }
}

fn loaded_info(loaded: &LoadedContract) -> ContractInfo {
    contract_info(
        &loaded.path.display().to_string(),
        &loaded.digest,
        &loaded.contract.issue.id,
        loaded.contract.schema_version,
    )
}

fn contract_error(err: &ContractError) -> (&'static str, String) {
    match err {
        ContractError::UnsupportedSchema { .. } => {
            (rules::CONTRACT_UNSUPPORTED_SCHEMA, err.to_string())
        }
        _ => (rules::CONTRACT_INVALID, err.to_string()),
    }
}

fn evidence_error(err: &EvidenceError) -> String {
    err.to_string()
}

fn approval_error(err: &ApprovalError) -> String {
    err.to_string()
}

fn emit(report: &Report, format: Format) -> i32 {
    match format {
        Format::Human => print!("{}", report.render_human()),
        Format::Json => println!("{}", report.render_json()),
    }
    report.summary.exit_code
}

fn run_contract(cli: &Cli, command: &ContractCommand) -> i32 {
    let path = cli.contract.display().to_string();
    match Contract::load(&cli.contract) {
        Ok(loaded) => {
            match command {
                ContractCommand::Validate => match cli.format {
                    Format::Human => println!("contract is valid: {path} ({})", loaded.digest),
                    Format::Json => println!(
                        "{}",
                        serde_json::json!({
                            "schema_version": 1,
                            "valid": true,
                            "digest": loaded.digest,
                            "issue_id": loaded.contract.issue.id,
                        })
                    ),
                },
                ContractCommand::Digest => match cli.format {
                    Format::Human => println!("{}", loaded.digest),
                    Format::Json => println!(
                        "{}",
                        serde_json::json!({
                            "schema_version": 1,
                            "digest": loaded.digest,
                        })
                    ),
                },
            }
            0
        }
        Err(err) => {
            eprintln!("error: {err}");
            2
        }
    }
}

fn run_approve(cli: &Cli, head: &str, approved_by: &str, approved_at: Option<&str>) -> i32 {
    if approved_by.trim().is_empty() {
        eprintln!("error: --approved-by must not be empty");
        return 2;
    }
    let loaded = match Contract::load(&cli.contract) {
        Ok(loaded) => loaded,
        Err(err) => {
            eprintln!("error: {err}");
            return 2;
        }
    };
    let repo = match GitRepository::discover(&cli.repo) {
        Ok(repo) => repo,
        Err(err) => {
            eprintln!("error: {err}");
            return 2;
        }
    };
    let head_sha = match repo.resolve_commit(head) {
        Ok(sha) => sha,
        Err(err) => {
            eprintln!("error: {err}");
            return 2;
        }
    };
    let approval = Approval {
        schema_version: APPROVAL_SCHEMA_VERSION,
        head_sha,
        contract_digest: loaded.digest,
        approved_by: approved_by.to_string(),
        approved_at: approved_at.map(ToString::to_string),
        authenticated: false,
    };
    match cli.format {
        Format::Json => println!(
            "{}",
            serde_json::to_string_pretty(&approval).expect("approval serialization")
        ),
        Format::Human => {
            println!("approval record for {}", approval.head_sha);
            println!("contract: {}", approval.contract_digest);
            println!("approved_by: {}", approval.approved_by);
            if let Some(at) = &approval.approved_at {
                println!("approved_at: {at}");
            }
            println!(
                "authenticated: false (this record is NOT authenticated; enforce approval in an external system)"
            );
        }
    }
    0
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn freeze_start_relations_are_classified() {
        assert_eq!(classify_freeze_start(true, true), FreezeStartRelation::Same);
        assert_eq!(
            classify_freeze_start(true, false),
            FreezeStartRelation::Stricter
        );
        assert_eq!(
            classify_freeze_start(false, true),
            FreezeStartRelation::Relaxed
        );
        assert_eq!(
            classify_freeze_start(false, false),
            FreezeStartRelation::Incomparable
        );
    }
}
