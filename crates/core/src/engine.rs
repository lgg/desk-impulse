use crate::*;
use anyhow::{ensure, Result};
use std::{
    collections::BTreeMap,
    sync::atomic::{AtomicBool, Ordering},
    time::{Duration, Instant},
};
pub struct Control<'a> {
    pub cancelled: &'a AtomicBool,
    pub deadline: Instant,
}
impl Control<'_> {
    pub fn check(&self) -> std::result::Result<(), Status> {
        if self.cancelled.load(Ordering::Acquire) {
            Err(Status::Cancelled)
        } else if Instant::now() >= self.deadline {
            Err(Status::Timeout)
        } else {
            Ok(())
        }
    }
}
pub trait Platform {
    fn snapshot(&self, source: &str) -> InvocationContext;
    fn windows(&self, recent: bool) -> Result<Vec<Window>>;
    fn displays(&self) -> Result<Vec<Display>>;
    fn condition(
        &mut self,
        condition: &Condition,
        ctx: &InvocationContext,
        outputs: &BTreeMap<String, Output>,
        control: &Control<'_>,
    ) -> Result<bool>;
    fn execute(
        &mut self,
        action: &Action,
        settings: &Settings,
        ctx: &InvocationContext,
        outputs: &BTreeMap<String, Output>,
        control: &Control<'_>,
    ) -> Outcome;
}
pub trait TriggerSource {
    fn source(&self) -> &str;
    fn resolve(&self, settings: &Settings) -> Result<String>;
}
pub fn resolve_intent(settings: &Settings, intent: &CommandIntent) -> Result<String> {
    ensure!(
        intent.parameters.is_empty(),
        "Parameter overrides require a typed provider"
    );
    let matches: Vec<_> = settings
        .actions
        .iter()
        .filter(|a| a.id == intent.alias || a.name.eq_ignore_ascii_case(&intent.alias))
        .collect();
    ensure!(matches.len() == 1, "Action is missing or ambiguous");
    Ok(matches[0].id.clone())
}
pub struct Registry {
    providers: BTreeMap<String, ProviderDescriptor>,
}
impl Registry {
    pub fn new() -> Self {
        Self {
            providers: BTreeMap::new(),
        }
    }
    pub fn register(&mut self, p: ProviderDescriptor) -> Result<()> {
        ensure!(
            p.protocol == PROTOCOL
                && !p.namespace.is_empty()
                && !self.providers.contains_key(&p.namespace),
            "Incompatible or duplicate provider"
        );
        self.providers.insert(p.namespace.clone(), p);
        Ok(())
    }
    pub fn descriptors(&self) -> impl Iterator<Item = &ProviderDescriptor> {
        self.providers.values()
    }
}
impl Default for Registry {
    fn default() -> Self {
        Self::new()
    }
}
fn checked_outcome(mut outcome: Outcome, control: &Control<'_>) -> Outcome {
    if let Err(status) = control.check() {
        outcome.status = status;
        outcome.message =
            "Action exceeded its deadline or was cancelled; side effects may have occurred".into();
        outcome.output = None;
    }
    outcome
}
pub fn run(
    platform: &mut dyn Platform,
    settings: &Settings,
    id: &str,
    ctx: &InvocationContext,
    cancelled: &AtomicBool,
) -> Outcome {
    let Some(action) = settings.actions.iter().find(|a| a.id == id) else {
        return Outcome::new(Status::Failed, "Action missing");
    };
    let mut outputs = BTreeMap::new();
    let control = Control {
        cancelled,
        deadline: Instant::now() + Duration::from_secs(300),
    };
    if let Err(s) = control.check() {
        return Outcome::new(s, "Action interrupted");
    }
    let Action::Workflow { steps } = &action.action else {
        if action.action.requires_workflow() {
            return Outcome::new(Status::Failed, "Action requires preceding workflow outputs")
                .with_diagnostic(DiagnosticCode::WorkflowFailed);
        }
        return checked_outcome(
            platform.execute(&action.action, settings, ctx, &outputs, &control),
            &control,
        );
    };
    let mut details = Vec::new();
    let mut layouts = Vec::new();
    let mut result = (|| {
        let mut previous = false;
        let mut failed = false;
        let mut executed = 0;
        let mut completed = 0;
        let mut last: Option<(String, Output)> = None;
        for step in steps {
            if let Err(s) = control.check() {
                return Outcome::new(s, "Workflow interrupted");
            }
            let step_control = Control {
                cancelled,
                deadline: control
                    .deadline
                    .min(Instant::now() + Duration::from_millis(step.timeout_ms)),
            };
            outputs.remove(&step.action);
            if last.as_ref().is_some_and(|(id, _)| id == &step.action) {
                last = None;
            }
            let condition = match &step.condition {
                Condition::Always => Ok(true),
                Condition::PreviousSucceeded => Ok(previous),
                c => platform.condition(c, ctx, &outputs, &step_control),
            };
            if let Err(status) = step_control.check() {
                if status == Status::Cancelled || !step.continue_on_error {
                    return Outcome::new(status, "Workflow condition interrupted");
                }
                previous = false;
                failed = true;
                continue;
            }
            match condition {
                Ok(false) => {
                    previous = false;
                    continue;
                }
                Err(_) => {
                    previous = false;
                    failed = true;
                    if !step.continue_on_error {
                        return Outcome::new(
                            if completed > 0 {
                                Status::Partial
                            } else {
                                Status::Failed
                            },
                            "Workflow condition failed",
                        )
                        .with_diagnostic(DiagnosticCode::WorkflowFailed);
                    }
                    continue;
                }
                Ok(true) => {}
            }
            let Some(next) = settings.actions.iter().find(|a| a.id == step.action) else {
                return Outcome::new(Status::Failed, "Workflow action missing");
            };
            if matches!(next.action, Action::Workflow { .. }) {
                return Outcome::new(Status::Failed, "Nested workflow rejected");
            }
            let outcome = checked_outcome(
                platform.execute(&next.action, settings, ctx, &outputs, &step_control),
                &step_control,
            );
            for code in outcome.diagnostic.iter().chain(&outcome.details) {
                if !details.contains(code) {
                    details.push(*code);
                }
            }
            layouts.extend(outcome.layouts.iter().cloned());
            executed += 1;
            previous = outcome.status == Status::Success;
            if matches!(outcome.status, Status::Success | Status::Partial) {
                completed += 1;
            }
            if let Some(output) = outcome
                .output
                .clone()
                .filter(|_| matches!(outcome.status, Status::Success | Status::Partial))
            {
                outputs.insert(step.action.clone(), output.clone());
                last = Some((step.action.clone(), output));
            }
            if !previous {
                failed = true;
                if !step.continue_on_error || outcome.status == Status::Cancelled {
                    if outcome.status == Status::Failed && completed > 0 {
                        return Outcome::new(
                            Status::Partial,
                            "Workflow stopped after earlier completed steps",
                        )
                        .with_diagnostic(DiagnosticCode::WorkflowFailed);
                    }
                    return outcome;
                }
            }
        }
        let mut out = Outcome::new(
            if failed {
                if completed == 0 {
                    Status::Failed
                } else {
                    Status::Partial
                }
            } else {
                Status::Success
            },
            format!("Workflow completed: {executed} step(s)"),
        );
        out.output = last.map(|(_, output)| output);
        if failed {
            out.diagnostic = Some(DiagnosticCode::WorkflowFailed);
        } else if executed == 0 {
            out.diagnostic = Some(DiagnosticCode::WorkflowSkipped);
        }
        checked_outcome(out, &control)
    })();
    result.details = details;
    result.layouts = layouts;
    checked_outcome(result, &control)
}
#[cfg(test)]
mod tests {
    use super::*;
    struct Mock(usize);
    impl Platform for Mock {
        fn snapshot(&self, _: &str) -> InvocationContext {
            InvocationContext::default()
        }
        fn windows(&self, _: bool) -> Result<Vec<Window>> {
            Ok(vec![])
        }
        fn displays(&self) -> Result<Vec<Display>> {
            Ok(vec![])
        }
        fn condition(
            &mut self,
            _: &Condition,
            _: &InvocationContext,
            _: &BTreeMap<String, Output>,
            _: &Control<'_>,
        ) -> Result<bool> {
            Ok(true)
        }
        fn execute(
            &mut self,
            _: &Action,
            _: &Settings,
            _: &InvocationContext,
            _: &BTreeMap<String, Output>,
            _: &Control<'_>,
        ) -> Outcome {
            self.0 += 1;
            Outcome::success("ok")
        }
    }
    #[test]
    fn sequencing_and_cancellation() {
        let mut s = Settings::default();
        s.actions.push(ActionSpec {
            id: "a".into(),
            name: "A".into(),
            action: Action::Undo,
        });
        s.actions.push(ActionSpec {
            id: "b".into(),
            name: "B".into(),
            action: Action::Workflow {
                steps: vec![
                    Step {
                        action: "a".into(),
                        condition: Condition::Always,
                        continue_on_error: false,
                        timeout_ms: 1000
                    };
                    2
                ],
            },
        });
        let mut m = Mock(0);
        let stop = AtomicBool::new(false);
        assert_eq!(
            run(&mut m, &s, "b", &InvocationContext::default(), &stop).status,
            Status::Success
        );
        assert_eq!(m.0, 2);
        stop.store(true, Ordering::Release);
        assert_eq!(
            run(&mut m, &s, "b", &InvocationContext::default(), &stop).status,
            Status::Cancelled
        );
        assert_eq!(m.0, 2);
    }
    struct External;
    impl TriggerSource for External {
        fn source(&self) -> &str {
            "test-external"
        }
        fn resolve(&self, _: &Settings) -> Result<String> {
            Ok("a".into())
        }
    }
    #[test]
    fn non_keyboard_dispatch() {
        let mut s = Settings::default();
        s.actions.push(ActionSpec {
            id: "a".into(),
            name: "A".into(),
            action: Action::Undo,
        });
        let mut platform = Mock(0);
        assert_eq!(
            dispatch_trigger(&mut platform, &s, &External, &AtomicBool::new(false)).status,
            Status::Success
        );
        assert_eq!(platform.0, 1);
    }
}

pub trait ActionProvider: Send {
    fn descriptor(&self) -> ProviderDescriptor;
    fn validate(&self, action_id: &str, parameters: &serde_json::Value) -> Result<()>;
    fn invoke(
        &mut self,
        action_id: &str,
        parameters: &serde_json::Value,
        context: &InvocationContext,
        control: &Control<'_>,
    ) -> Outcome;
}
#[derive(Default)]
pub struct ProviderRegistry {
    descriptors: Registry,
    handlers: BTreeMap<String, Box<dyn ActionProvider>>,
}
impl ProviderRegistry {
    pub fn register(&mut self, provider: Box<dyn ActionProvider>) -> Result<()> {
        let d = provider.descriptor();
        let name = d.namespace.clone();
        self.descriptors.register(d)?;
        self.handlers.insert(name, provider);
        Ok(())
    }
    pub fn dispatch(
        &mut self,
        namespace: &str,
        id: &str,
        params: &serde_json::Value,
        ctx: &InvocationContext,
        c: &Control<'_>,
    ) -> Outcome {
        if let Err(status) = c.check() {
            return Outcome::new(status, "Provider request interrupted");
        }
        let Some(p) = self.handlers.get_mut(namespace) else {
            return Outcome::new(Status::Unsupported, "Provider unavailable");
        };
        if !p.descriptor().action_ids.iter().any(|a| a == id) || p.validate(id, params).is_err() {
            return Outcome::new(Status::Failed, "Provider request rejected");
        }
        if let Err(status) = c.check() {
            return Outcome::new(status, "Provider request interrupted before invocation");
        }
        checked_outcome(p.invoke(id, params, ctx, c), c)
    }
    pub fn descriptors(&self) -> impl Iterator<Item = &ProviderDescriptor> {
        self.descriptors.descriptors()
    }
}
pub fn dispatch_trigger(
    platform: &mut dyn Platform,
    settings: &Settings,
    trigger: &dyn TriggerSource,
    cancel: &AtomicBool,
) -> Outcome {
    let id = match trigger.resolve(settings) {
        Ok(id) => id,
        Err(_) => return Outcome::new(Status::Failed, "Trigger action not resolved"),
    };
    let ctx = platform.snapshot(trigger.source());
    run(platform, settings, &id, &ctx, cancel)
}
#[cfg(test)]
mod provider_tests {
    use super::*;
    struct Example;
    impl ActionProvider for Example {
        fn descriptor(&self) -> ProviderDescriptor {
            ProviderDescriptor {
                namespace: "test.local".into(),
                version: "1".into(),
                protocol: PROTOCOL,
                action_ids: vec!["integer".into()],
                capabilities: vec![],
                permissions: vec![],
                parameter_schema: serde_json::json!({"type":"integer"}),
            }
        }
        fn validate(&self, _: &str, p: &serde_json::Value) -> Result<()> {
            ensure!(
                p.as_i64().is_some_and(|i| i32::try_from(i).is_ok()),
                "Integer required"
            );
            Ok(())
        }
        fn invoke(
            &mut self,
            _: &str,
            p: &serde_json::Value,
            _: &InvocationContext,
            _: &Control<'_>,
        ) -> Outcome {
            Outcome::success("Typed example completed")
                .with_output(Output::ExitCode(p.as_i64().unwrap() as i32))
        }
    }
    #[test]
    fn registered_provider_dispatch() {
        let mut r = ProviderRegistry::default();
        r.register(Box::new(Example)).unwrap();
        assert!(r.register(Box::new(Example)).is_err());
        let stop = AtomicBool::new(false);
        let c = Control {
            cancelled: &stop,
            deadline: Instant::now() + Duration::from_secs(1),
        };
        let ctx = InvocationContext::default();
        let out = r.dispatch("test.local", "integer", &serde_json::json!(42), &ctx, &c);
        assert!(matches!(out.output, Some(Output::ExitCode(42))));
        assert_eq!(
            r.dispatch("test.local", "integer", &serde_json::json!("bad"), &ctx, &c)
                .status,
            Status::Failed
        );
    }
}

#[cfg(test)]
mod regression_tests {
    use super::*;
    struct Probe {
        calls: usize,
        fail: bool,
        cancel: bool,
    }
    impl Platform for Probe {
        fn snapshot(&self, _: &str) -> InvocationContext {
            InvocationContext::default()
        }
        fn windows(&self, _: bool) -> Result<Vec<Window>> {
            Ok(vec![])
        }
        fn displays(&self) -> Result<Vec<Display>> {
            Ok(vec![])
        }
        fn condition(
            &mut self,
            _: &Condition,
            _: &InvocationContext,
            _: &BTreeMap<String, Output>,
            _: &Control<'_>,
        ) -> Result<bool> {
            Ok(false)
        }
        fn execute(
            &mut self,
            _: &Action,
            _: &Settings,
            _: &InvocationContext,
            outputs: &BTreeMap<String, Output>,
            c: &Control<'_>,
        ) -> Outcome {
            self.calls += 1;
            if self.cancel {
                c.cancelled.store(true, Ordering::Release);
            }
            if self.fail && self.calls == 1 {
                return Outcome::new(Status::Failed, "failure").with_output(Output::ExitCode(99));
            }
            assert!(outputs.is_empty(), "Failed action leaked its output");
            Outcome::success("done")
        }
    }
    fn scenario(continue_on_error: bool, condition: Condition) -> Settings {
        let mut s = Settings::default();
        for id in ["a", "b"] {
            s.actions.push(ActionSpec {
                id: id.into(),
                name: id.into(),
                action: Action::Undo,
            });
        }
        s.actions.push(ActionSpec {
            id: "w".into(),
            name: "workflow".into(),
            action: Action::Workflow {
                steps: vec![
                    Step {
                        action: "a".into(),
                        condition: Condition::Always,
                        continue_on_error,
                        timeout_ms: 1000,
                    },
                    Step {
                        action: "b".into(),
                        condition,
                        continue_on_error: false,
                        timeout_ms: 1000,
                    },
                ],
            },
        });
        s
    }
    #[test]
    fn failure_stops_or_continues_without_invalid_outputs() {
        for policy in [false, true] {
            let mut p = Probe {
                calls: 0,
                fail: true,
                cancel: false,
            };
            let s = scenario(policy, Condition::Always);
            let out = run(
                &mut p,
                &s,
                "w",
                &InvocationContext::default(),
                &AtomicBool::new(false),
            );
            assert_eq!(p.calls, if policy { 2 } else { 1 });
            assert_eq!(
                out.status,
                if policy {
                    Status::Partial
                } else {
                    Status::Failed
                }
            );
        }
    }
    #[test]
    fn failed_previous_skips_conditional_step() {
        let mut p = Probe {
            calls: 0,
            fail: true,
            cancel: false,
        };
        let s = scenario(true, Condition::PreviousSucceeded);
        assert_eq!(
            run(
                &mut p,
                &s,
                "w",
                &InvocationContext::default(),
                &AtomicBool::new(false)
            )
            .status,
            Status::Failed
        );
        assert_eq!(p.calls, 1);
    }
    #[test]
    fn cancellation_during_final_step_is_not_success() {
        let mut p = Probe {
            calls: 0,
            fail: false,
            cancel: true,
        };
        let s = scenario(true, Condition::Always);
        assert_eq!(
            run(
                &mut p,
                &s,
                "w",
                &InvocationContext::default(),
                &AtomicBool::new(false)
            )
            .status,
            Status::Cancelled
        );
        assert_eq!(p.calls, 1);
    }
    #[test]
    fn intentionally_skipped_workflow_reports_no_steps_ran() {
        let mut p = Probe {
            calls: 0,
            fail: false,
            cancel: false,
        };
        let mut s = scenario(true, Condition::PreviousSucceeded);
        if let Action::Workflow { steps } = &mut s.actions.last_mut().unwrap().action {
            steps[0].condition = Condition::PreviousSucceeded;
        }
        let out = run(
            &mut p,
            &s,
            "w",
            &InvocationContext::default(),
            &AtomicBool::new(false),
        );
        assert_eq!(p.calls, 0);
        assert_eq!(out.diagnostic, Some(DiagnosticCode::WorkflowSkipped));
        assert_eq!(
            out.redacted().message,
            "Workflow skipped; no step conditions matched"
        );
        assert!(out.output.is_none());
    }
    #[test]
    fn expired_control_rejects_late_success() {
        let stop = AtomicBool::new(false);
        let c = Control {
            cancelled: &stop,
            deadline: Instant::now(),
        };
        let out = checked_outcome(
            Outcome::success("late").with_output(Output::ExitCode(0)),
            &c,
        );
        assert_eq!(out.status, Status::Timeout);
        assert!(out.output.is_none());
    }
}

#[cfg(test)]
mod repeated_output_tests {
    use super::*;
    struct PlatformProbe(usize);
    impl Platform for PlatformProbe {
        fn snapshot(&self, _: &str) -> InvocationContext {
            InvocationContext::default()
        }
        fn windows(&self, _: bool) -> Result<Vec<Window>> {
            Ok(vec![])
        }
        fn displays(&self) -> Result<Vec<Display>> {
            Ok(vec![])
        }
        fn condition(
            &mut self,
            _: &Condition,
            _: &InvocationContext,
            _: &BTreeMap<String, Output>,
            _: &Control<'_>,
        ) -> Result<bool> {
            Ok(true)
        }
        fn execute(
            &mut self,
            _: &Action,
            _: &Settings,
            _: &InvocationContext,
            outputs: &BTreeMap<String, Output>,
            _: &Control<'_>,
        ) -> Outcome {
            self.0 += 1;
            assert!(!outputs.contains_key("a"));
            if self.0 == 1 {
                Outcome::success("first").with_output(Output::ExitCode(0))
            } else {
                Outcome::new(Status::Failed, "second failed")
            }
        }
    }
    #[test]
    fn failed_repeat_cannot_leak_previous_output_from_workflow() {
        let mut settings = Settings::default();
        settings.actions.push(ActionSpec {
            id: "a".into(),
            name: "a".into(),
            action: Action::Undo,
        });
        settings.actions.push(ActionSpec {
            id: "w".into(),
            name: "w".into(),
            action: Action::Workflow {
                steps: vec![
                    Step {
                        action: "a".into(),
                        condition: Condition::Always,
                        continue_on_error: true,
                        timeout_ms: 1000
                    };
                    2
                ],
            },
        });
        let mut platform = PlatformProbe(0);
        let out = run(
            &mut platform,
            &settings,
            "w",
            &InvocationContext::default(),
            &AtomicBool::new(false),
        );
        assert_eq!(platform.0, 2);
        assert_eq!(out.status, Status::Partial);
        assert!(out.output.is_none());
    }
}

#[cfg(test)]
mod public_effect_tests {
    use super::*;
    #[test]
    fn timeout_retains_typed_recovery_details_without_output() {
        let cancelled = AtomicBool::new(true);
        let control = Control {
            cancelled: &cancelled,
            deadline: Instant::now(),
        };
        let outcome = checked_outcome(
            Outcome::new(Status::Partial, "private URL")
                .with_diagnostic(DiagnosticCode::LayoutOutcomeUnknown)
                .with_output(Output::ExitCode(42))
                .with_layout(LayoutSummary {
                    verified: 1,
                    changed: 1,
                    failed: 1,
                    remaining: 1,
                    unknown: 1,
                }),
            &control,
        )
        .redacted();
        assert_eq!(outcome.status, Status::Cancelled);
        assert!(outcome.output.is_none());
        assert_eq!(
            outcome.diagnostic,
            Some(DiagnosticCode::LayoutOutcomeUnknown)
        );
        assert_eq!(outcome.layouts[0].unknown, 1);
        assert!(outcome.message.contains("Undo evidence retained"));
        assert!(!outcome.message.contains("private URL"));
    }
}

#[cfg(test)]
mod provider_cancellation_regression {
    use super::*;
    use std::sync::Arc;

    struct CancelsDuringValidation(Arc<AtomicBool>);

    impl ActionProvider for CancelsDuringValidation {
        fn descriptor(&self) -> ProviderDescriptor {
            ProviderDescriptor {
                namespace: "test.cancel".into(),
                version: "1".into(),
                protocol: PROTOCOL,
                action_ids: vec!["cancel".into()],
                capabilities: vec![],
                permissions: vec![],
                parameter_schema: serde_json::json!({}),
            }
        }
        fn validate(&self, _: &str, _: &serde_json::Value) -> Result<()> {
            self.0.store(true, std::sync::atomic::Ordering::SeqCst);
            Ok(())
        }
        fn invoke(
            &mut self,
            _: &str,
            _: &serde_json::Value,
            _: &InvocationContext,
            _: &Control<'_>,
        ) -> Outcome {
            panic!("cancelled provider must not be invoked")
        }
    }

    #[test]
    fn cancellation_during_validation_prevents_invocation() {
        let stop = Arc::new(AtomicBool::new(false));
        let mut registry = ProviderRegistry::default();
        registry
            .register(Box::new(CancelsDuringValidation(stop.clone())))
            .unwrap();
        let control = Control {
            cancelled: &stop,
            deadline: Instant::now() + std::time::Duration::from_secs(30),
        };
        let outcome = registry.dispatch(
            "test.cancel",
            "cancel",
            &serde_json::Value::Null,
            &InvocationContext::default(),
            &control,
        );
        assert_eq!(outcome.status, Status::Cancelled);
    }
}

#[cfg(test)]
mod continued_effect_regressions {
    use super::*;

    struct EffectPlatform {
        calls: usize,
        cancel_second: bool,
    }

    impl Platform for EffectPlatform {
        fn snapshot(&self, _: &str) -> InvocationContext {
            InvocationContext::default()
        }

        fn windows(&self, _: bool) -> Result<Vec<Window>> {
            Ok(Vec::new())
        }

        fn displays(&self) -> Result<Vec<Display>> {
            Ok(Vec::new())
        }

        fn condition(
            &mut self,
            _: &Condition,
            _: &InvocationContext,
            _: &BTreeMap<String, Output>,
            _: &Control<'_>,
        ) -> Result<bool> {
            Ok(true)
        }

        fn execute(
            &mut self,
            _: &Action,
            _: &Settings,
            _: &InvocationContext,
            outputs: &BTreeMap<String, Output>,
            control: &Control<'_>,
        ) -> Outcome {
            self.calls += 1;
            if self.calls == 1 {
                return Outcome::new(Status::Failed, "private path")
                    .with_diagnostic(DiagnosticCode::LayoutOutcomeUnknown)
                    .with_layout(LayoutSummary {
                        verified: 0,
                        changed: 0,
                        failed: 1,
                        remaining: 1,
                        unknown: 1,
                    })
                    .with_output(Output::ExitCode(42));
            }
            assert!(outputs.is_empty(), "failed step must not expose output");
            if self.cancel_second {
                control.cancelled.store(true, Ordering::Release);
            }
            Outcome::success("private second result").with_layout(LayoutSummary {
                verified: 2,
                changed: 2,
                failed: 0,
                remaining: 0,
                unknown: 0,
            })
        }
    }

    fn workflow_settings() -> Settings {
        Settings {
            actions: vec![
                ActionSpec {
                    id: "first".into(),
                    name: "First".into(),
                    action: Action::Undo,
                },
                ActionSpec {
                    id: "second".into(),
                    name: "Second".into(),
                    action: Action::Undo,
                },
                ActionSpec {
                    id: "workflow".into(),
                    name: "Workflow".into(),
                    action: Action::Workflow {
                        steps: ["first", "second"]
                            .into_iter()
                            .map(|id| Step {
                                action: id.into(),
                                condition: Condition::Always,
                                continue_on_error: true,
                                timeout_ms: 1000,
                            })
                            .collect(),
                    },
                },
            ],
            ..Settings::default()
        }
    }

    #[test]
    fn continued_failure_retains_all_safe_effects() {
        let settings = workflow_settings();
        let mut platform = EffectPlatform {
            calls: 0,
            cancel_second: false,
        };
        let outcome = run(
            &mut platform,
            &settings,
            "workflow",
            &InvocationContext::default(),
            &AtomicBool::new(false),
        )
        .redacted();
        assert_eq!(platform.calls, 2);
        assert_eq!(outcome.status, Status::Partial);
        assert!(outcome
            .details
            .contains(&DiagnosticCode::LayoutOutcomeUnknown));
        assert_eq!(outcome.layouts.len(), 2);
        assert_eq!(outcome.layouts[0].unknown, 1);
        assert_eq!(outcome.layouts[1].verified, 2);
        assert!(outcome.output.is_none());
        assert!(!outcome.message.contains("private"));
    }

    #[test]
    fn later_cancellation_preserves_earlier_uncertainty_and_latest_effect() {
        let settings = workflow_settings();
        let mut platform = EffectPlatform {
            calls: 0,
            cancel_second: true,
        };
        let outcome = run(
            &mut platform,
            &settings,
            "workflow",
            &InvocationContext::default(),
            &AtomicBool::new(false),
        )
        .redacted();
        assert_eq!(platform.calls, 2);
        assert_eq!(outcome.status, Status::Cancelled);
        assert!(outcome
            .details
            .contains(&DiagnosticCode::LayoutOutcomeUnknown));
        assert_eq!(outcome.layouts.len(), 2);
        assert_eq!(outcome.layouts[1].changed, 2);
        assert!(outcome.output.is_none());
    }
}
