//! Isolated post-quantum MLS availability and size benchmark.
//!
//! This workspace is deliberately separate from the main Oxicord workspace:
//! the current Discord voice crate (`davey`) pins an older HPKE/libcrux graph
//! that cannot coexist with OpenMLS 0.10's provider in one Cargo resolution.
//! Nothing here is production code, and passing it is not a security proof.

use std::time::Instant;

use openmls::prelude::*;
use openmls::prelude::tls_codec::*;
use openmls_basic_credential::SignatureKeyPair;
use openmls_rust_crypto::OpenMlsRustCrypto;
use openmls_traits::OpenMlsProvider;

const SUITE: Ciphersuite = Ciphersuite::MLS_128_MLKEM768X25519_AES256GCM_SHA384_Ed25519;

fn credential(
    identity: &[u8],
    provider: &OpenMlsRustCrypto,
) -> (CredentialWithKey, SignatureKeyPair) {
    let signer = SignatureKeyPair::new(SUITE.signature_algorithm()).expect("signature key");
    signer.store(provider.storage()).expect("store signer");
    let credential = BasicCredential::new(identity.to_vec());
    (
        CredentialWithKey {
            credential: credential.into(),
            signature_key: signer.public().into(),
        },
        signer,
    )
}

fn main() {
    let alice_provider = OpenMlsRustCrypto::default();
    let bob_provider = OpenMlsRustCrypto::default();
    let (alice_credential, alice_signer) = credential(b"alice", &alice_provider);
    let (bob_credential, bob_signer) = credential(b"bob", &bob_provider);

    let started = Instant::now();
    let bob_key_package = KeyPackage::builder()
        .build(SUITE, &bob_provider, &bob_signer, bob_credential)
        .expect("key package");
    let key_package_ms = started.elapsed().as_secs_f64() * 1000.0;
    let key_package_bytes = bob_key_package
        .key_package()
        .tls_serialize_detached()
        .expect("serialize key package")
        .len();

    let config = MlsGroupCreateConfig::builder()
        .ciphersuite(SUITE)
        .use_ratchet_tree_extension(true)
        .build();
    let started = Instant::now();
    let mut alice = MlsGroup::new_with_group_id(
        &alice_provider,
        &alice_signer,
        &config,
        GroupId::from_slice(b"pq-benchmark"),
        alice_credential,
    )
    .expect("group");
    let group_create_ms = started.elapsed().as_secs_f64() * 1000.0;

    let started = Instant::now();
    let (commit, welcome, _) = alice
        .add_members(
            &alice_provider,
            &alice_signer,
            std::slice::from_ref(bob_key_package.key_package()),
        )
        .expect("add member");
    alice
        .merge_pending_commit(&alice_provider)
        .expect("merge commit");
    let add_ms = started.elapsed().as_secs_f64() * 1000.0;
    let commit_bytes = commit.tls_serialize_detached().expect("commit bytes").len();
    let welcome_bytes = welcome.tls_serialize_detached().expect("welcome bytes").len();

    let welcome = match MlsMessageIn::tls_deserialize_exact(
        &welcome.tls_serialize_detached().expect("welcome bytes"),
    )
    .expect("welcome in")
    .extract()
    {
        MlsMessageBodyIn::Welcome(welcome) => welcome,
        _ => panic!("expected a welcome"),
    };
    let join_config = MlsGroupJoinConfig::builder()
        .use_ratchet_tree_extension(true)
        .build();
    let started = Instant::now();
    let mut bob = StagedWelcome::new_from_welcome(
        &bob_provider,
        &join_config,
        welcome,
        Some(alice.export_ratchet_tree().into()),
    )
    .expect("stage welcome")
    .into_group(&bob_provider)
    .expect("join");
    let join_ms = started.elapsed().as_secs_f64() * 1000.0;

    let mut encrypt_total = 0.0;
    let mut decrypt_total = 0.0;
    let mut ciphertext_bytes = 0;
    for index in 0..5 {
        let started = Instant::now();
        let message = alice
            .create_message(
                &alice_provider,
                &alice_signer,
                format!("post-quantum benchmark message {index}").as_bytes(),
            )
            .expect("encrypt");
        encrypt_total += started.elapsed().as_secs_f64() * 1000.0;
        let serialized = message.tls_serialize_detached().expect("serialize");
        ciphertext_bytes = serialized.len();
        let started = Instant::now();
        let inbound = MlsMessageIn::tls_deserialize_exact(&serialized).expect("message in");
        let processed = bob
            .process_message(
                &bob_provider,
                inbound.try_into_protocol_message().expect("protocol message"),
            )
            .expect("decrypt");
        decrypt_total += started.elapsed().as_secs_f64() * 1000.0;
        assert!(matches!(
            processed.into_content(),
            ProcessedMessageContent::ApplicationMessage(_)
        ));
    }

    println!("suite: {SUITE:?}");
    println!("key_package_ms: {key_package_ms:.3}");
    println!("group_create_ms: {group_create_ms:.3}");
    println!("add_and_commit_ms: {add_ms:.3}");
    println!("join_from_welcome_ms: {join_ms:.3}");
    println!("encrypt_avg_ms: {:.3}", encrypt_total / 5.0);
    println!("decrypt_avg_ms: {:.3}", decrypt_total / 5.0);
    println!("key_package_bytes: {key_package_bytes}");
    println!("commit_bytes: {commit_bytes}");
    println!("welcome_bytes: {welcome_bytes}");
    println!("application_ciphertext_bytes: {ciphertext_bytes}");
}
