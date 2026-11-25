-- What only Flectar Mail Sync kept, once 075 left the group: its group
-- state, the shared copies of snoozes and scheduled sends, the passwords,
-- sign-ins and app keys it carried between devices, and the ids accounts and
-- templates had on every device. Nothing else refers to these tables;
-- dropping `synced_sends` drops its triggers, which write to
-- `synced_send_files_gone`, so it goes first.
DROP TABLE IF EXISTS synced_sends;
DROP TABLE IF EXISTS synced_send_files_gone;
DROP TABLE IF EXISTS synced_snoozes;
DROP TABLE IF EXISTS sign_in_shares;
DROP TABLE IF EXISTS sign_in_arrivals;
DROP TABLE IF EXISTS sign_in_holds;
DROP TABLE IF EXISTS app_key_shares;
DROP TABLE IF EXISTS device_sync_mirror;
DROP TABLE IF EXISTS device_sync_outbox;
DROP TABLE IF EXISTS device_sync_local;
DROP TABLE IF EXISTS device_sync;

-- The trigger and index go before their column can.
DROP TRIGGER IF EXISTS accounts_sync_id;
DROP INDEX IF EXISTS idx_accounts_sync_id;
ALTER TABLE accounts DROP COLUMN sync_id;
DROP TRIGGER IF EXISTS snippets_sync_id;
DROP INDEX IF EXISTS idx_snippets_sync_id;
ALTER TABLE snippets DROP COLUMN sync_id;
