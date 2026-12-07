# Consolidate and resume

Keep checkpoints (`current_problem`, `working_diagnosis`, `next_action`, optional `plan_text`, `memory_refs`, `pending_task`) accurate; distinguish proposals, delivery, and help (skipped tasks ≠ failure).

On a new conversation, reload instructions and prepare memory. Explicitly `start` or `resume` the intended session (a valid native ticket works with either; `resume` keeps the session ID). Follow `next_call` on stale memory refs or `pending_evidence` before trusting old diagnoses; reading never binds or processes work.

When the learner stops for now, call `end_sitting` once and close in one line (the lesson stays open for their next message). Disclose save limits once.

<!-- executable-recipe: end_sitting -->
```json
{"schema":"learner-model/v2","action":"end_sitting"}
```

## Pending work and unbound capture

Inspect `session_choices`, `pending_events`, and `pending_work` (`unbound_only: true`) as needed; read selected originals with `memory(read)`. Explicitly pass `selected_unbound_event_ids` on `start`/`resume` rather than pulling a backlog; `turn_ref` is context only.

<!-- executable-recipe: pending_session_choices -->
```json
{"schema":"learner-model/v2","action":"session_choices"}
```

<!-- executable-recipe: pending_session_events -->
```json
{"schema":"learner-model/v2","action":"pending_events","session_id":"$PRIOR_SESSION_ID","limit":16}
```

<!-- executable-recipe: pending_event_read -->
```json
{"schema":"learner-model/v2","action":"read","refs":[{"kind":"event","id":"$PENDING_EVENT_ID"}]}
```

<!-- executable-recipe: pending_unbound_work -->
```json
{"schema":"learner-model/v2","action":"pending_work","unbound_only":true,"limit":16}
```

## Native resume

Pass exact ticket/text and current revision (use `turn_ref` if already captured). Cite only returned `captured_event_ids`.

<!-- executable-recipe: native_resume -->
```json
{"schema":"learner-model/v2","action":"update","request_id":"example-native-resume","native_capture":{"ticket":"$NATIVE_TICKET","text":"$EXACT_CURRENT_TEXT"},"session":{"operation":"resume","session_id":"$SAVED_SESSION_ID","expected_revision":1}}
```
