//! Call and shared-media state, independent of signaling and media devices.

use std::future::Future;

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum CallMedia {
    Audio,
    AudioVideo,
}

/// Media runtime effects. The domain state does not own transport connections
/// or audio/video devices; application adapters implement this capability.
pub trait CallPort {
    type Peer;
    type Error;

    fn prepare_call(
        &self,
        peer: Self::Peer,
        media: CallMedia,
    ) -> impl Future<Output = Result<(), Self::Error>> + Send;

    fn dial_call(
        &self,
        peer: Self::Peer,
        media: CallMedia,
    ) -> impl Future<Output = Result<(), Self::Error>> + Send;

    fn hangup_call(&self) -> impl Future<Output = Result<(), Self::Error>> + Send;
    fn hangup_peer(&self, peer: Self::Peer)
    -> impl Future<Output = Result<(), Self::Error>> + Send;
    fn mute_call(&self, muted: bool) -> impl Future<Output = Result<(), Self::Error>> + Send;
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CallTransitionError {
    AlreadyInCall,
    NotRinging,
    NoIncomingInvitation,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum CallPhase<CallId, ChatId, Peer> {
    Idle,
    Outgoing {
        call_id: CallId,
        chat_id: ChatId,
        peer: Peer,
        media: CallMedia,
    },
    Incoming {
        call_id: CallId,
        chat_id: ChatId,
        peer: Peer,
        media: CallMedia,
    },
    Active {
        call_id: CallId,
        chat_id: ChatId,
        peer: Peer,
        participants: Vec<Peer>,
        media: CallMedia,
        muted: bool,
    },
}

impl<CallId: Copy, ChatId: Copy, Peer: Copy> CallPhase<CallId, ChatId, Peer> {
    pub fn is_idle(&self) -> bool {
        matches!(self, Self::Idle)
    }

    pub fn is_video(&self) -> bool {
        matches!(self.media(), Some(CallMedia::AudioVideo))
    }

    pub fn media(&self) -> Option<CallMedia> {
        match self {
            Self::Idle => None,
            Self::Outgoing { media, .. }
            | Self::Incoming { media, .. }
            | Self::Active { media, .. } => Some(*media),
        }
    }

    pub fn peer(&self) -> Option<Peer> {
        match self {
            Self::Idle => None,
            Self::Outgoing { peer, .. }
            | Self::Incoming { peer, .. }
            | Self::Active { peer, .. } => Some(*peer),
        }
    }

    pub fn chat_id(&self) -> Option<ChatId> {
        match self {
            Self::Idle => None,
            Self::Outgoing { chat_id, .. }
            | Self::Incoming { chat_id, .. }
            | Self::Active { chat_id, .. } => Some(*chat_id),
        }
    }

    pub fn call_id(&self) -> Option<CallId> {
        match self {
            Self::Idle => None,
            Self::Outgoing { call_id, .. }
            | Self::Incoming { call_id, .. }
            | Self::Active { call_id, .. } => Some(*call_id),
        }
    }

    /// Remote participants currently known to this call. Empty while ringing.
    pub fn participants(&self) -> &[Peer] {
        match self {
            Self::Active { participants, .. } => participants,
            _ => &[],
        }
    }

    /// Begin ringing only when no other call owns the capability.
    pub fn ring(
        &mut self,
        call_id: CallId,
        chat_id: ChatId,
        peer: Peer,
        media: CallMedia,
        incoming: bool,
    ) -> Result<(), CallTransitionError> {
        if !self.is_idle() {
            return Err(CallTransitionError::AlreadyInCall);
        }
        *self = if incoming {
            Self::Incoming { call_id, chat_id, peer, media }
        } else {
            Self::Outgoing { call_id, chat_id, peer, media }
        };
        Ok(())
    }

    /// Apply acceptance after the application has completed signaling. Failed
    /// signaling must leave the ringing state untouched for retry.
    pub fn activate(&mut self, participants: Vec<Peer>) -> Result<(), CallTransitionError> {
        self.activate_with_mute(participants, false)
    }

    pub fn activate_with_mute(
        &mut self,
        participants: Vec<Peer>,
        muted: bool,
    ) -> Result<(), CallTransitionError> {
        let (call_id, chat_id, peer, media) = match self {
            Self::Outgoing { call_id, chat_id, peer, media }
            | Self::Incoming { call_id, chat_id, peer, media } => {
                (*call_id, *chat_id, *peer, *media)
            }
            _ => return Err(CallTransitionError::NotRinging),
        };
        *self = Self::Active { call_id, chat_id, peer, participants, media, muted };
        Ok(())
    }
}

impl<CallId: Copy, ChatId: Copy, Peer: Copy + PartialEq> CallPhase<CallId, ChatId, Peer> {
    /// A media connection may activate only its matching incoming invitation.
    pub fn connect_incoming(&mut self, connected_peer: Peer) -> bool {
        if !matches!(self, Self::Incoming { peer, .. } if *peer == connected_peer) {
            return false;
        }
        self.activate(vec![connected_peer]).is_ok()
    }

    /// Remove a remote participant. Other participants keep the group call
    /// alive; the last departure ends it. Unrelated/stale events are ignored.
    /// Returns whether the call state changed.
    pub fn participant_left(&mut self, departed_peer: Peer) -> bool {
        match self {
            Self::Active { peer, participants, .. } => {
                if !participants.contains(&departed_peer) {
                    return false;
                }
                participants.retain(|participant| *participant != departed_peer);
                if let Some(next_peer) = participants.first() {
                    if *peer == departed_peer {
                        *peer = *next_peer;
                    }
                } else {
                    *self = Self::Idle;
                }
                true
            }
            Self::Incoming { peer, .. } | Self::Outgoing { peer, .. } if *peer == departed_peer => {
                *self = Self::Idle;
                true
            }
            _ => false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SharedMediaPhase<CallId, ChatId, Peer, Track> {
    Idle,
    Outgoing {
        session_id: CallId,
        chat_id: ChatId,
        peer: Peer,
        playlist: Vec<Track>,
        playlist_index: u32,
    },
    Incoming {
        session_id: CallId,
        chat_id: ChatId,
        peer: Peer,
        playlist: Vec<Track>,
        playlist_index: u32,
    },
    Active {
        session_id: CallId,
        chat_id: ChatId,
        peer: Peer,
        playlist: Vec<Track>,
        playlist_index: u32,
    },
}

impl<CallId, ChatId, Peer, Track> Default for SharedMediaPhase<CallId, ChatId, Peer, Track> {
    fn default() -> Self {
        Self::Idle
    }
}

impl<CallId: Copy, ChatId: Copy, Peer: Copy, Track> SharedMediaPhase<CallId, ChatId, Peer, Track> {
    pub fn is_idle(&self) -> bool {
        matches!(self, Self::Idle)
    }

    pub fn peer(&self) -> Option<Peer> {
        match self {
            Self::Idle => None,
            Self::Outgoing { peer, .. }
            | Self::Incoming { peer, .. }
            | Self::Active { peer, .. } => Some(*peer),
        }
    }

    pub fn chat_id(&self) -> Option<ChatId> {
        match self {
            Self::Idle => None,
            Self::Outgoing { chat_id, .. }
            | Self::Incoming { chat_id, .. }
            | Self::Active { chat_id, .. } => Some(*chat_id),
        }
    }

    pub fn session_id(&self) -> Option<CallId> {
        match self {
            Self::Idle => None,
            Self::Outgoing { session_id, .. }
            | Self::Incoming { session_id, .. }
            | Self::Active { session_id, .. } => Some(*session_id),
        }
    }

    pub fn playlist(&self) -> &[Track] {
        match self {
            Self::Idle => &[],
            Self::Outgoing { playlist, .. }
            | Self::Incoming { playlist, .. }
            | Self::Active { playlist, .. } => playlist,
        }
    }

    pub fn playlist_index(&self) -> Option<u32> {
        match self {
            Self::Idle => None,
            Self::Outgoing { playlist_index, .. }
            | Self::Incoming { playlist_index, .. }
            | Self::Active { playlist_index, .. } => Some(*playlist_index),
        }
    }

    /// Commit a local invitation response after it has been sent successfully.
    pub fn respond(&mut self, accepted: bool) -> Result<(), CallTransitionError> {
        if !matches!(self, Self::Incoming { .. }) {
            return Err(CallTransitionError::NoIncomingInvitation);
        }
        let Self::Incoming { session_id, chat_id, peer, playlist, playlist_index } =
            std::mem::take(self)
        else {
            unreachable!("incoming phase checked above");
        };
        if accepted {
            *self = Self::Active { session_id, chat_id, peer, playlist, playlist_index };
        }
        Ok(())
    }
}

impl<CallId: Copy + PartialEq, ChatId: Copy, Peer: Copy + PartialEq, Track>
    SharedMediaPhase<CallId, ChatId, Peer, Track>
{
    /// Only the invited peer and current session can resolve an outgoing invite.
    /// Stale responses are ignored without changing the active playlist.
    pub fn receive_response(&mut self, sender: Peer, id: CallId, accepted: bool) -> bool {
        if !matches!(self, Self::Outgoing { session_id, peer, .. } if *session_id == id && *peer == sender)
        {
            return false;
        }
        let Self::Outgoing { session_id, chat_id, peer, playlist, playlist_index } =
            std::mem::take(self)
        else {
            unreachable!("outgoing phase checked above");
        };
        if accepted {
            *self = Self::Active { session_id, chat_id, peer, playlist, playlist_index };
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    type Call = CallPhase<u64, u64, u64>;
    type Shared = SharedMediaPhase<u64, u64, u64, String>;

    #[test]
    fn a_second_call_cannot_replace_ringing_or_active_state() {
        let mut call = Call::Idle;
        call.ring(1, 10, 20, CallMedia::AudioVideo, false).unwrap();
        let ringing = call.clone();
        assert_eq!(
            call.ring(2, 11, 21, CallMedia::Audio, true),
            Err(CallTransitionError::AlreadyInCall)
        );
        assert_eq!(call, ringing);
        call.activate(vec![20, 21]).unwrap();
        let active = call.clone();
        assert_eq!(
            call.ring(2, 11, 21, CallMedia::Audio, false),
            Err(CallTransitionError::AlreadyInCall)
        );
        assert_eq!(call, active);
        assert!(call.is_video());
        assert_eq!(call.call_id(), Some(1));
        assert_eq!(call.chat_id(), Some(10));
        assert_eq!(call.participants(), &[20, 21]);
    }

    #[test]
    fn only_a_ringing_call_can_be_activated() {
        let mut call = Call::Idle;
        assert_eq!(call.activate(vec![20]), Err(CallTransitionError::NotRinging));
        assert!(call.is_idle());
        call.ring(1, 10, 20, CallMedia::Audio, true).unwrap();
        call.activate(vec![20]).unwrap();
        let active = call.clone();
        assert_eq!(call.activate(vec![21]), Err(CallTransitionError::NotRinging));
        assert_eq!(call, active);
        assert!(!call.is_video());
        assert_eq!(call.peer(), Some(20));
    }

    #[test]
    fn an_unrelated_media_connection_cannot_accept_an_invitation() {
        let mut call = Call::Idle;
        call.ring(1, 10, 20, CallMedia::Audio, true).unwrap();
        let incoming = call.clone();
        assert!(!call.connect_incoming(21));
        assert_eq!(call, incoming);
        assert!(call.connect_incoming(20));
        assert!(matches!(call, Call::Active { .. }));
        assert_eq!(call.participants(), &[20]);
        assert!(!call.connect_incoming(20));
    }

    #[test]
    fn group_call_survives_primary_peer_departure_until_last_participant_leaves() {
        let mut call = Call::Active {
            call_id: 1,
            chat_id: 10,
            peer: 20,
            participants: vec![20, 21],
            media: CallMedia::AudioVideo,
            muted: true,
        };
        let original = call.clone();
        assert!(!call.participant_left(99));
        assert_eq!(call, original);
        assert!(call.participant_left(20));
        assert_eq!(call.peer(), Some(21));
        assert_eq!(call.participants(), &[21]);
        assert!(matches!(call, Call::Active { muted: true, .. }));
        assert!(call.participant_left(21));
        assert!(call.is_idle());
        assert!(!call.participant_left(21));
    }

    #[test]
    fn only_the_ringing_peer_can_cancel_a_pending_call() {
        for incoming in [true, false] {
            let mut call = Call::Idle;
            call.ring(1, 10, 20, CallMedia::Audio, incoming).unwrap();
            assert!(!call.participant_left(21));
            assert!(!call.is_idle());
            assert!(call.participant_left(20));
            assert!(call.is_idle());
        }
    }

    fn outgoing_invite() -> Shared {
        Shared::Outgoing {
            session_id: 1,
            chat_id: 10,
            peer: 20,
            playlist: vec!["track one".into(), "track two".into()],
            playlist_index: 1,
        }
    }

    #[test]
    fn shared_media_rejects_wrong_peer_and_stale_session() {
        let mut shared = outgoing_invite();
        let original = shared.clone();
        assert!(!shared.receive_response(21, 1, true));
        assert!(!shared.receive_response(20, 2, true));
        assert_eq!(shared, original);
        assert!(shared.receive_response(20, 1, true));
        assert!(matches!(shared, Shared::Active { .. }));
        assert_eq!(shared.playlist(), &["track one", "track two"]);
        assert_eq!(shared.playlist_index(), Some(1));
        assert!(!shared.receive_response(20, 1, false));
        assert!(matches!(shared, Shared::Active { .. }));
    }

    #[test]
    fn rejecting_shared_media_returns_to_idle() {
        let mut shared = outgoing_invite();
        assert!(shared.receive_response(20, 1, false));
        assert!(shared.is_idle());
        assert!(shared.playlist().is_empty());
        assert_eq!(shared.playlist_index(), None);
    }

    #[test]
    fn local_response_requires_incoming_invitation() {
        let mut shared = outgoing_invite();
        let original = shared.clone();
        assert_eq!(shared.respond(true), Err(CallTransitionError::NoIncomingInvitation));
        assert_eq!(shared, original);
        shared = Shared::Incoming {
            session_id: 1,
            chat_id: 10,
            peer: 20,
            playlist: vec!["track".into()],
            playlist_index: 0,
        };
        shared.respond(true).unwrap();
        assert!(matches!(shared, Shared::Active { .. }));
        assert_eq!(shared.playlist(), &["track"]);
    }
}
