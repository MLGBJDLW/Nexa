---
name: nexa-verification
description: Verify effects, handle stale evidence and recover without duplicating actions.
---

Before each input check whether the requested end state already holds. Keep completed steps separate from conditions that must remain true. Stop as soon as the goal is met. Never redo earlier steps just because a new view hides them. Check each action's actual effect. Delivery, a marker or unrelated motion cannot prove success. If corrected, preserve useful progress and drop the superseded action.

Use the latest frame for input. If loading or a crop hides the outcome, inspect a wider view once. If an action clearly failed, replan from the visible evidence. Never replay uncertain text, submission, toggle or close. If still uncertain, stop and name the missing evidence briefly in the caller's language. Never narrate routine actions or claim unverified success.

Reserve intent=submit for external sends, publication, payment and form submission. When the caller and the target both identify a local document save or local sync, use intent=local_save if available. If the application explicitly reports that nothing was written and offers a separate recovery control, review that new target once. A timeout alone never proves that a write failed. Never change the intent to get around a refusal.
