# Legacy learner-model/v2 executable recipes (test fixture)

<!-- executable-recipe: start_capture -->
```json
{"schema":"learner-model/v2","action":"update","request_id":"monday-start","session":{"operation":"start","client_ref":"monday_session","goal":"Coefficients"},"reported_events":[{"external_event_key":"monday-1","speaker":"learner","kind":"message","text":"x² − 5x + 6 = 0: a=1, b=−5, c=6; roots 2,3."}]}
```

<!-- executable-recipe: observe_answer -->
```json
{"schema":"learner-model/v2","action":"update","request_id":"monday-answer","observations":[{"client_ref":"monday_work","kind":"learner_work","description":"Reads all three coefficients and both roots correctly.","events":[{"event_id":"$MONDAY_EVENT_ID","role":"learner_response"}],"attempt":{"label":"Quadratic coefficients","question":"a, b, c and the roots of x²−5x+6=0","first_try":"right","help":"none","cold":false}}],"event_dispositions":[{"event_id":"$MONDAY_EVENT_ID","outcome":"processed"}],"session":{"operation":"use","session_id":"$MONDAY_SESSION_ID","expected_revision":1}}
```

<!-- executable-recipe: describe_and_checkpoint -->
```json
{"schema":"learner-model/v2","action":"update","request_id":"monday-describe","memory_edits":[{"operation":"create","client_ref":"quadratic_memory","record":{"title":"Coefficients","scope":"Quadratics","summary":"One correct substitution.","state_text":"Monday: correct substitution; transfer untested.","current_basis":[{"observation_id":"$MONDAY_OBSERVATION_ID"}]},"reason":"Record work.","change_basis":[{"observation_id":"$MONDAY_OBSERVATION_ID"}]}],"session":{"operation":"use","session_id":"$MONDAY_SESSION_ID","expected_revision":2},"checkpoint":{"current_problem":"Coefficients","working_diagnosis":"One success","next_action":"Confirm the correct work; ask why.","goal_steps":[{"step":"Read a, b, c","status":"done"},{"step":"Use the formula","status":"doing"}],"memory_refs":[{"memory_id":"quadratic_memory","revision":"after_edit"}]}}
```

<!-- executable-recipe: new_conversation_capture -->
```json
{"schema":"learner-model/v2","action":"update","request_id":"tuesday-start","session":{"operation":"start","client_ref":"tuesday_session","goal":"Coefficients"},"reported_events":[{"external_event_key":"tuesday-1","speaker":"learner","kind":"message","text":"2x²+7x+3=0: b is unknown x."},{"external_event_key":"tuesday-2","speaker":"learner","kind":"message","text":"x²−4x+1=0: b is x, not −4."}]}
```

<!-- executable-recipe: revise_memory -->
```json
{"schema":"learner-model/v2","action":"update","request_id":"tuesday-revise","observations":[{"client_ref":"tuesday_work","kind":"learner_work","description":"Twice calls b unknown x.","events":[{"event_id":"$TUESDAY_EVENT_1_ID","role":"learner_response"},{"event_id":"$TUESDAY_EVENT_2_ID","role":"learner_response"}],"conditions_text":"Two equations.","assistance_text":"No correction.","attempt":{"label":"b vs x","question":"b in x²+5x","first_try":"wrong","help":"none","cold":false}}],"memory_edits":[{"operation":"revise","memory_id":"$MEMORY_ID","expected_revision":1,"record":{"title":"Coefficients","scope":"Quadratics","summary":"One formula success; b/x confusion.","state_text":"Monday: one success; transfer untested. Tuesday: b/x confusion. Next distinguish roles.","current_basis":[{"observation_id":"$MONDAY_OBSERVATION_ID"},{"new_observation":"tuesday_work"}]},"change_kind":"new_observation","reason":"Reconcile both days.","change_basis":[{"new_observation":"tuesday_work"}]}],"event_dispositions":[{"event_id":"$TUESDAY_EVENT_1_ID","outcome":"processed"},{"event_id":"$TUESDAY_EVENT_2_ID","outcome":"processed"}],"session":{"operation":"use","session_id":"$TUESDAY_SESSION_ID","expected_revision":1},"checkpoint":{"current_problem":"Coefficients","working_diagnosis":"b/x confusion","next_action":"Contrast b and x.","memory_refs":[{"memory_id":"$MEMORY_ID","revision":"after_edit"}]}}
```

<!-- executable-recipe: reselect_eight_supports -->
```json
{"schema":"learner-model/v2","action":"update","request_id":"reselect-support","session":{"operation":"use","session_id":"$SESSION_ID","expected_revision":1},"memory_edits":[{"operation":"revise","memory_id":"$MEMORY_ID","expected_revision":1,"record":{"title":"Coefficients","scope":"Quadratics","summary":"$CURRENT_SUMMARY","state_text":"$CURRENT_DESCRIPTION","current_basis":[{"observation_id":"$O1"},{"observation_id":"$O2"},{"observation_id":"$O3"},{"observation_id":"$O4"},{"observation_id":"$O5"},{"observation_id":"$O6"},{"observation_id":"$O7"},{"observation_id":"$O8"}]},"change_kind":"editorial","reason":"Reselect support.","change_basis":[{"observation_id":"$O8"}]}]}
```

<!-- executable-recipe: observe_preference -->
```json
{"schema":"learner-model/v2","action":"update","request_id":"preference","observations":[{"client_ref":"preference","kind":"self_report","description":"Learner asks for one question at a time.","events":[{"event_id":"$EVENT_ID","role":"learner_response"}]}],"event_dispositions":[{"event_id":"$EVENT_ID","outcome":"processed"}]}
```

<!-- executable-recipe: no_change -->
```json
{"schema":"learner-model/v2","action":"update","request_id":"no-change","event_dispositions":[{"event_id":"$EVENT_ID","outcome":"no_change"}]}
```

<!-- executable-recipe: report_image_transcription -->
```json
{"schema":"learner-model/v2","action":"update","request_id":"image","reported_events":[{"external_event_key":"image-transcription-1","speaker":"learner","kind":"image_transcription","text":"x = 2","metadata":{"origin":"model_reported","attachments":[{"path":"$IMAGE_PATH","media_type":"image/png","available_form":"model_reported"}],"coverage":"Transcribed answer; other marks not verified."}}]}
```

<!-- executable-recipe: planned_task_after_failed_start -->
```json
{"schema":"learner-model/v2","action":"update","request_id":"plan-repair","turn_ref":"$CURRENT_EVENT_ID","session":{"operation":"start","client_ref":"halves_session","goal":"$CURRENT_GOAL","selected_unbound_event_ids":["$CURRENT_EVENT_ID"]},"checkpoint":{"current_problem":"$CURRENT_PROBLEM","working_diagnosis":"$WORKING_DIAGNOSIS","next_action":"$PLANNED_NEXT_ACTION","plan_text":"$PLANNED_TASK_CONDITIONS_AND_HELP","pending_task":null},"event_dispositions":[{"event_id":"$CURRENT_EVENT_ID","outcome":"no_change"}]}
```

<!-- executable-recipe: end_sitting -->
```json
{"schema":"learner-model/v2","action":"end_sitting"}
```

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

<!-- executable-recipe: native_resume -->
```json
{"schema":"learner-model/v2","action":"update","request_id":"example-native-resume","native_capture":{"ticket":"$NATIVE_TICKET","text":"$EXACT_CURRENT_TEXT"},"session":{"operation":"resume","session_id":"$SAVED_SESSION_ID","expected_revision":1}}
```
