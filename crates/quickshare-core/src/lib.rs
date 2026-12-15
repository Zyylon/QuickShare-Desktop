pub mod account;
pub mod airdrop;
pub mod config;
pub mod discovery;
pub mod proto;
pub mod protocol;
pub mod transfer;
pub mod transport;

pub use account::{
    GoogleAccount, TrustedContact, ensure_fresh_account, fetch_trusted_contacts,
    refresh_access_token, sign_in_with_google,
};
pub use airdrop::{
    AIRDROP_CAPABILITY_FLAGS, AIRDROP_SERVICE_TYPE, send_files_airdrop, start_airdrop_receiver,
};
pub use config::{DeviceType, QuickShareConfig, Visibility};
pub use discovery::{DiscoveredDevice, DiscoveryEvent, DiscoveryManager};
pub use protocol::FileOffer;
pub use transfer::{
    IncomingTransferPrompt, TransferEvent, handle_incoming_stream, send_files,
    send_files_over_stream, send_text, start_receiver,
};
