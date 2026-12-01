namespace Vesper
theorem ci_missing_service_fails (policy : MissingServicePolicy) :
    service_gate false RunEnvironment.ContinuousIntegration policy =
      ServiceGate.RequiredServiceUnavailable := by rfl

theorem available_service_is_ready (env : RunEnvironment) (policy : MissingServicePolicy) :
    service_gate true env policy = ServiceGate.ServiceAvailable := by rfl

theorem local_fail_closed_requires_service :
    service_gate false RunEnvironment.Developer MissingServicePolicy.FailClosed =
      ServiceGate.RequiredServiceUnavailable := by rfl

theorem local_skip_keeps_nonpassing_state :
    service_gate false RunEnvironment.Developer MissingServicePolicy.ReportUnsupported =
      ServiceGate.Unsupported := by rfl
end Vesper
