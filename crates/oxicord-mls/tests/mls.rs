//! MLS group behaviour, membership changes, replay protection and the vault.

use oxicord_mls::{MlsDevice, Received};

fn pair() -> (MlsDevice, MlsDevice, Vec<u8>) {
    let mut alice = MlsDevice::new("alice-device").unwrap();
    let mut bob = MlsDevice::new("bob-device").unwrap();
    let group = b"channel-1".to_vec();
    alice.create_group(&group).unwrap();
    let change = alice.add_member(&group, &bob.key_package().unwrap()).unwrap();
    bob.join_group(
        &group,
        change.welcome.as_deref().unwrap(),
        change.ratchet_tree.as_deref().unwrap(),
    )
    .unwrap();
    (alice, bob, group)
}

#[test]
fn both_members_encrypt_and_decrypt_and_replay_is_rejected() {
    let (mut alice, mut bob, group) = pair();
    let first = alice.encrypt(&group, b"hello bob").unwrap();
    assert!(!first.windows(9).any(|window| window == b"hello bob"));
    let (kind, plaintext) = bob.receive(&group, &first).unwrap();
    assert_eq!(kind, Received::Application);
    assert_eq!(plaintext.as_deref(), Some(&b"hello bob"[..]));

    // Replaying the exact ciphertext must not yield the plaintext again.
    assert!(bob.receive(&group, &first).is_err());

    let back = bob.encrypt(&group, b"hello alice").unwrap();
    let (_, plaintext) = alice.receive(&group, &back).unwrap();
    assert_eq!(plaintext.as_deref(), Some(&b"hello alice"[..]));
}

#[test]
fn removing_a_member_advances_the_epoch_and_blocks_new_messages() {
    let (mut alice, mut bob, group) = pair();
    let before = alice.encrypt(&group, b"before").unwrap();
    assert!(bob.receive(&group, &before).is_ok());

    let removal = alice.remove_member(&group, b"bob-device").unwrap();
    // Bob learns about his own removal from the commit.
    let _ = bob.receive(&group, &removal.commit);

    let after = alice.encrypt(&group, b"after").unwrap();
    assert!(
        bob.receive(&group, &after).is_err(),
        "removed member decrypted a post-removal message"
    );
    assert_eq!(alice.members(&group).unwrap().len(), 1);
}

#[test]
fn a_third_member_requires_the_commit_before_new_epoch_messages() {
    let (mut alice, mut bob, group) = pair();
    let mut charlie = MlsDevice::new("charlie-device").unwrap();
    let change = alice.add_member(&group, &charlie.key_package().unwrap()).unwrap();
    charlie
        .join_group(
            &group,
            change.welcome.as_deref().unwrap(),
            change.ratchet_tree.as_deref().unwrap(),
        )
        .unwrap();

    let message = alice.encrypt(&group, b"new epoch").unwrap();
    assert!(
        bob.receive(&group, &message).is_err(),
        "member decrypted a message from an epoch it had not merged"
    );
    bob.receive(&group, &change.commit).unwrap();
    let (_, plaintext) = bob.receive(&group, &message).unwrap();
    assert_eq!(plaintext.as_deref(), Some(&b"new epoch"[..]));
    let (_, plaintext) = charlie.receive(&group, &message).unwrap();
    assert_eq!(plaintext.as_deref(), Some(&b"new epoch"[..]));
}

#[test]
fn sealed_state_restores_membership_and_message_keys() {
    let (mut alice, mut bob, group) = pair();
    let sealed = alice.seal("correct horse battery").unwrap();
    assert!(!sealed.windows(11).any(|window| window == b"alice-device"));
    let mut restored = MlsDevice::open("correct horse battery", &sealed).unwrap();
    assert!(restored.has_group(&group));

    let message = restored.encrypt(&group, b"from the restored device").unwrap();
    let (_, plaintext) = bob.receive(&group, &message).unwrap();
    assert_eq!(plaintext.as_deref(), Some(&b"from the restored device"[..]));

    assert!(MlsDevice::open("wrong password", &sealed).is_err());
    let mut tampered = sealed.clone();
    let last = tampered.len() - 1;
    tampered[last] ^= 1;
    assert!(MlsDevice::open("correct horse battery", &tampered).is_err());
}

#[test]
fn vault_rejects_short_passphrases() {
    let device = MlsDevice::new("device").unwrap();
    assert!(device.seal("short").is_err());
}

#[test]
fn groups_are_scoped_to_one_conversation() {
    let mut alice = MlsDevice::new("alice-scope").unwrap();
    let mut bob = MlsDevice::new("bob-scope").unwrap();
    let first = b"channel-one".to_vec();
    let second = b"channel-two".to_vec();

    alice.create_group(&first).unwrap();
    let change = alice.add_member(&first, &bob.key_package().unwrap()).unwrap();
    bob.join_group(
        &first,
        change.welcome.as_deref().unwrap(),
        change.ratchet_tree.as_deref().unwrap(),
    )
    .unwrap();

    alice.create_group(&second).unwrap();
    let change = alice.add_member(&second, &bob.key_package().unwrap()).unwrap();
    bob.join_group(
        &second,
        change.welcome.as_deref().unwrap(),
        change.ratchet_tree.as_deref().unwrap(),
    )
    .unwrap();

    let one = alice.encrypt(&first, b"only channel one").unwrap();
    assert!(
        bob.receive(&second, &one).is_err(),
        "a channel-one ciphertext was accepted by the channel-two group"
    );
    let (_, plaintext) = bob.receive(&first, &one).unwrap();
    assert_eq!(plaintext.as_deref(), Some(&b"only channel one"[..]));
}
