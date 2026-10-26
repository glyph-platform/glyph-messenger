//! Backup application adapter for the headless session.

use super::*;

pub(super) fn do_export_store_backup(
    store: &Store,
    include_profile: bool,
    include_chats: bool,
) -> Result<StoreBackupData> {
    let profile = if include_profile { Some(store.profile()?) } else { None };
    let (chats, messages, contacts) = if include_chats {
        let chats = store.chats()?;
        let messages = store.all_messages()?;
        let contacts = store.contacts()?;
        (Some(chats), Some(messages), Some(contacts))
    } else {
        (None, None, None)
    };
    Ok(StoreBackupData { profile, chats, messages, contacts })
}

pub(super) fn do_import_store_data(store: &Store, data: StoreBackupData) -> Result<ImportReport> {
    let mut report = ImportReport::default();
    if let Some(profile) = data.profile {
        store.set_profile(&profile)?;
        report.profile_imported = true;
    }
    if let Some(contacts) = data.contacts {
        for c in contacts {
            let _ = store.upsert_contact(&c);
            report.contacts_imported += 1;
        }
    }
    if let Some(chats) = data.chats {
        for c in chats {
            let _ = store.upsert_chat(&c);
            report.chats_imported += 1;
        }
    }
    if let Some(messages) = data.messages {
        for m in messages {
            let _ = store.insert_message(&m);
            report.messages_imported += 1;
        }
    }
    Ok(report)
}

pub(super) fn export_store_backup(
    state: &RunState,
    include_profile: bool,
    include_chats: bool,
) -> Result<StoreBackupData> {
    do_export_store_backup(&state.store, include_profile, include_chats)
}

pub(super) async fn import_store_backup(
    state: &mut RunState,
    data: StoreBackupData,
) -> Result<ImportReport> {
    let new_profile = data.profile.clone();
    let report = do_import_store_data(&state.store, data)?;
    if let Some(profile) = new_profile {
        state.identity.profile = profile;
        let _ = state.app_tx.send(AppEvent::Profile(state.identity.profile.clone())).await;
        broadcast_own_profile(state).await;
    }
    emit_snapshot(state).await;
    if let Some(active) = state.messaging.active_chat {
        emit_messages(state, active).await;
    }
    Ok(report)
}
