//! Application read port exposed to presentation code.
//!
//! The concrete database stays inside the core adapter. Consumers can supply
//! an in-memory implementation without opening storage or starting a session.

use std::sync::Arc;

use glyph_domain::{identity::IdentityQueries, messaging::MessagingQueries};
use glyph_protocol::ChatId;
use glyph_store::{ChatRecord, ContactRecord, MessageRecord, Profile, Store};

use crate::{CoreError, Result};

/// Read-only application projections. Mutations go through [`crate::AppCommand`].
pub trait ReadQueries: Send + Sync {
    fn profile(&self) -> Result<Profile>;
    fn contacts(&self) -> Result<Vec<ContactRecord>>;
    fn chats(&self) -> Result<Vec<ChatRecord>>;
    fn messages(&self, chat_id: ChatId, limit: usize) -> Result<Vec<MessageRecord>>;
}

/// A shareable query capability with no access to storage writers.
///
/// The application facade does not export the concrete database:
///
/// ```compile_fail
/// use glyph_core::Store;
/// ```
///
/// A session exposes query and command capabilities, not a storage handle:
///
/// ```compile_fail
/// fn storage(session: &glyph_core::Session) {
///     let _ = session.store();
/// }
/// ```
///
/// ```compile_fail
/// fn storage_field(session: &glyph_core::Session) {
///     let _ = &session.store;
/// }
/// ```
///
/// Read capabilities cannot bypass application commands to mutate state:
///
/// ```compile_fail
/// fn replace_profile(queries: glyph_core::ReadModel, profile: glyph_core::Profile) {
///     queries.set_profile(&profile).unwrap();
/// }
/// ```
pub type ReadModel = Arc<dyn ReadQueries + Send + Sync>;

impl<T> ReadQueries for T
where
    T: IdentityQueries<Profile = Profile, Contact = ContactRecord, Error = CoreError>
        + MessagingQueries<
            ChatId = ChatId,
            Chat = ChatRecord,
            Message = MessageRecord,
            Error = CoreError,
        > + Send
        + Sync,
{
    fn profile(&self) -> Result<Profile> {
        IdentityQueries::profile(self)
    }

    fn contacts(&self) -> Result<Vec<ContactRecord>> {
        IdentityQueries::contacts(self)
    }

    fn chats(&self) -> Result<Vec<ChatRecord>> {
        MessagingQueries::chats(self)
    }

    fn messages(&self, chat_id: ChatId, limit: usize) -> Result<Vec<MessageRecord>> {
        MessagingQueries::messages(self, chat_id, limit)
    }
}

struct StoreQueries {
    store: Store,
}

impl IdentityQueries for StoreQueries {
    type Profile = Profile;
    type Contact = ContactRecord;
    type Error = CoreError;

    fn profile(&self) -> Result<Profile> {
        Ok(self.store.profile()?)
    }

    fn contacts(&self) -> Result<Vec<ContactRecord>> {
        Ok(self.store.contacts()?)
    }
}

impl MessagingQueries for StoreQueries {
    type ChatId = ChatId;
    type Chat = ChatRecord;
    type Message = MessageRecord;
    type Error = CoreError;

    fn chats(&self) -> Result<Vec<ChatRecord>> {
        Ok(self.store.chats()?)
    }

    fn messages(&self, chat_id: ChatId, limit: usize) -> Result<Vec<MessageRecord>> {
        Ok(self.store.messages(chat_id, limit)?)
    }
}

pub(crate) fn new(store: Store) -> ReadModel {
    Arc::new(StoreQueries { store })
}

#[cfg(test)]
mod tests {
    use super::*;
    use glyph_protocol::{EndpointId, MessageId};
    use glyph_store::MessageStatus;

    #[test]
    fn store_queries_return_owned_current_projections_with_scoped_message_limits() {
        let directory = std::env::temp_dir().join(format!(
            "glyph-read-queries-{}-{}",
            std::process::id(),
            std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_nanos()
        ));
        std::fs::create_dir(&directory).unwrap();
        let path = directory.join("glyph.redb");
        {
            let store = Store::open(&path).unwrap();
            let queries = new(store.clone());
            let peer = EndpointId([2; 32]);
            let chat = ChatRecord::group(ChatId::random(), "Team".into(), vec![peer]);
            let other_chat = ChatRecord::group(ChatId::random(), "Other team".into(), vec![peer]);
            store.upsert_chat(&chat).unwrap();
            store.upsert_chat(&other_chat).unwrap();
            store.upsert_contact(&ContactRecord::new(peer, "Alice".into())).unwrap();
            store
                .set_profile(&Profile { display_name: "Bob".into(), ..Profile::default() })
                .unwrap();

            let mut profile_snapshot = queries.profile().unwrap();
            profile_snapshot.display_name = "Local edit".into();
            assert_eq!(profile_snapshot.display_name, "Local edit");
            assert_eq!(queries.profile().unwrap().display_name, "Bob");
            store.set_display_name("Updated Bob").unwrap();
            assert_eq!(queries.clone().profile().unwrap().display_name, "Updated Bob");
            let contacts = queries.contacts().unwrap();
            assert_eq!(contacts.len(), 1);
            assert_eq!(contacts[0].endpoint_id, peer);
            assert_eq!(contacts[0].display_name, "Alice");
            assert_eq!(queries.chats().unwrap().len(), 2);

            for (chat_id, timestamp_ms, body) in
                [(chat.id, 1, "first"), (chat.id, 2, "latest"), (other_chat.id, 3, "unrelated")]
            {
                store
                    .insert_message(&MessageRecord {
                        id: MessageId::new(),
                        chat_id,
                        sender: peer,
                        body: body.into(),
                        timestamp_ms,
                        status: MessageStatus::Delivered,
                        outgoing: false,
                        attachments: vec![],
                    })
                    .unwrap();
            }
            let latest = queries.messages(chat.id, 1).unwrap();
            assert_eq!(latest.len(), 1);
            assert_eq!(latest[0].body, "latest");
            assert_eq!(latest[0].chat_id, chat.id);
            let history = queries.messages(chat.id, 10).unwrap();
            assert_eq!(
                history.iter().map(|message| message.body.as_str()).collect::<Vec<_>>(),
                ["first", "latest"]
            );
            assert!(queries.messages(chat.id, 0).unwrap().is_empty());
            assert!(queries.messages(ChatId::random(), 10).unwrap().is_empty());
        }
        // Release every adapter/database handle before deleting the Windows file.
        std::fs::remove_file(path).unwrap();
        std::fs::remove_dir(directory).unwrap();
    }

    struct UnavailableQueries;

    impl IdentityQueries for UnavailableQueries {
        type Profile = Profile;
        type Contact = ContactRecord;
        type Error = CoreError;

        fn profile(&self) -> Result<Profile> {
            Err(CoreError::Other("identity unavailable".into()))
        }

        fn contacts(&self) -> Result<Vec<ContactRecord>> {
            Err(CoreError::Other("contacts unavailable".into()))
        }
    }

    impl MessagingQueries for UnavailableQueries {
        type ChatId = ChatId;
        type Chat = ChatRecord;
        type Message = MessageRecord;
        type Error = CoreError;

        fn chats(&self) -> Result<Vec<ChatRecord>> {
            Err(CoreError::Other("chats unavailable".into()))
        }

        fn messages(&self, _: ChatId, _: usize) -> Result<Vec<MessageRecord>> {
            Err(CoreError::Other("messages unavailable".into()))
        }
    }

    #[test]
    fn read_model_preserves_capability_errors_without_empty_success_snapshots() {
        let queries: ReadModel = Arc::new(UnavailableQueries);
        assert_eq!(queries.profile().unwrap_err().to_string(), "identity unavailable");
        assert_eq!(queries.contacts().unwrap_err().to_string(), "contacts unavailable");
        assert_eq!(queries.chats().unwrap_err().to_string(), "chats unavailable");
        assert_eq!(
            queries.messages(ChatId::random(), 100).unwrap_err().to_string(),
            "messages unavailable"
        );
    }
}
