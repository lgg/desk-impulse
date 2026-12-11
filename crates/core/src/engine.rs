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
    fn windows(&self, recent: bool) -> Vec<Window>;
    fn displays(&self) -> Vec<Display>;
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
        return platform.execute(&action.action, settings, ctx, &outputs, &control);
    };
    let mut previous = true;
    let mut failed = false;
    let mut executed = 0;
    let mut last = None;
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
        let condition = match &step.condition {
            Condition::Always => Ok(true),
            Condition::PreviousSucceeded => Ok(previous),
            c => platform.condition(c, ctx, &outputs, &step_control),
        };
        match condition {
            Ok(false) => continue,
            Err(_) => {
                previous = false;
                failed = true;
                if !step.continue_on_error {
                    return Outcome::new(Status::Failed, "Workflow condition failed");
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
        let outcome = platform.execute(&next.action, settings, ctx, &outputs, &step_control);
        executed += 1;
        previous = outcome.status == Status::Success;
        if let Some(output) = outcome.output.clone() {
            outputs.insert(step.action.clone(), output.clone());
            last = Some(output);
        }
        if !previous {
            failed = true;
            if !step.continue_on_error || outcome.status == Status::Cancelled {
                return outcome;
            }
        }
    }
    let mut out = Outcome::new(
        if failed {
            Status::Partial
        } else {
            Status::Success
        },
        format!("Workflow completed: {executed} step(s)"),
    );
    out.output = last;
    out
}
#[cfg(test)]
mod tests {
    use super::*;
    struct Mock(usize);
    impl Platform for Mock {
        fn snapshot(&self, _: &str) -> InvocationContext {
            InvocationContext::default()
        }
        fn windows(&self, _: bool) -> Vec<Window> {
            vec![]
        }
        fn displays(&self) -> Vec<Display> {
            vec![]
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
        p.invoke(id, params, ctx, c)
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
