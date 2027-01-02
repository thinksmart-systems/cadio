//! Web workbench parametric URL sharing (`https://usecad.io/app/?example=...` & `#share=...`).
//!
//! Strictly confined to `cadio-app` so all five core CAD crates remain free of web/URL concerns.

pub mod share_link;

pub use share_link::{
    MAX_SHARE_DECOMPRESSED_BYTES, MAX_SHARE_PARAMS, MAX_SHARE_TOKEN_BYTES, SHARE_BASE_URL,
    SHARE_VERSION, ShareLinkError, ShareParamValue, SharePayload, SharePayloadKind,
    apply_rust_param_overrides, base64url_decode, base64url_encode, build_example_url,
    build_share_url, decode_share_token, encode_session_share_url, encode_share_token,
    parse_share_fragment, session_to_share_payload,
};
