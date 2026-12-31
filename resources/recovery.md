# Recover from timeout or changed desktop
- If NO_EFFECT with stale ID, get a new inventory and observation. Do not reuse old coordinates.
- APPLIED_UNVERIFIED: inspect only the targeted window to see whether requested state changed. No automatic repetition.
- UNKNOWN or timeout after dispatch: effect may have occurred; inspect before any additional action. Never repeat clicking, send, close, typing, or launch blindly.
- Cancellation of queued work can be immediate; in-flight operations may not be interruptible. Wait for state receipt/lease release and observe outcome. Do not interfere with other client's operations.
- If compositor/session disappears, reconnect through authorized host and re-enumerate; previous IDs invalid. No privilege escalation, lock-screen interaction, or system configuration change to work around a denial.
