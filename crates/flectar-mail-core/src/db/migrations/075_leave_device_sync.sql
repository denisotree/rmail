-- This app no longer syncs through Flectar Mail Sync. A profile that synced
-- leaves its group as a device with no other device would: every scheduled
-- send waits here, and goes out from here, as one the user made on this
-- device. `not_before` = 9223372036854775807 (`repo::actions::HELD`) holds a
-- send; one its JMAP server holds names its submission in `jmapHeld`. One the
-- server took (`jmapSubmissionAccepted`) went out and is left alone.

-- Another device's message, kept here as a draft to send in its place, is
-- that device's to send: its send ends here, and the draft goes with it (see
-- `convert`).
UPDATE pending_actions
SET state = 'cancelled', finished_at = CAST(strftime('%s', 'now') AS INTEGER) * 1000
WHERE kind = 'send' AND state IN ('pending', 'failed')
  AND json_extract(payload, '$.asIs') = 1
  AND json_extract(payload, '$.jmapSubmissionAccepted') IS NOT 1;

-- A send another device sent or cancelled is over here too.
UPDATE pending_actions
SET state = 'cancelled', finished_at = CAST(strftime('%s', 'now') AS INTEGER) * 1000
WHERE kind = 'send' AND state = 'pending' AND not_before = 9223372036854775807
  AND json_extract(payload, '$.jmapHeld.submissionId') IS NULL
  AND json_extract(payload, '$.jmapSubmissionAccepted') IS NOT 1
  AND json_extract(payload, '$.takenBack') IS NOT 1
  AND EXISTS (SELECT 1 FROM synced_sends s
              WHERE s.action_id = pending_actions.id AND s.state IN ('sent', 'cancelled'));

-- Another device may have handed the message to its mail server already: it
-- was to check first, and nothing here can check any more. It ends as a send
-- that may have gone out, for the user to look in Sent and send again.
UPDATE pending_actions
SET state = 'failed', finished_at = CAST(strftime('%s', 'now') AS INTEGER) * 1000,
    last_error = 'another of your devices may have sent this message already; check Sent before you send it again',
    payload = json_set(payload, '$.uncertain', json('true'))
WHERE kind = 'send' AND state = 'pending'
  AND json_extract(payload, '$.jmapSubmissionAccepted') IS NOT 1
  AND (json_extract(payload, '$.checkFirst') = 1
       OR (json_extract(payload, '$.takenBack') = 1
           AND EXISTS (SELECT 1 FROM synced_sends s
                       WHERE s.action_id = pending_actions.id
                         AND s.sending IS NOT NULL AND s.sending <> s.origin)));

-- Every other send held for its turn goes out at its time.
UPDATE pending_actions
SET not_before = COALESCE(json_extract(payload, '$.sendAt'),
                          (SELECT s.send_at FROM synced_sends s
                           WHERE s.action_id = pending_actions.id),
                          created_at)
WHERE kind = 'send' AND state = 'pending' AND not_before = 9223372036854775807
  AND json_extract(payload, '$.jmapHeld.submissionId') IS NULL
  AND json_extract(payload, '$.jmapSubmissionAccepted') IS NOT 1;

-- What only syncing read.
UPDATE pending_actions
SET payload = json_remove(payload, '$.syncedSend', '$.takenBack', '$.asIs', '$.checkFirst')
WHERE kind = 'send'
  AND (json_type(payload, '$.syncedSend') IS NOT NULL
       OR json_type(payload, '$.takenBack') IS NOT NULL
       OR json_type(payload, '$.asIs') IS NOT NULL
       OR json_type(payload, '$.checkFirst') IS NOT NULL);
