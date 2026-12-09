/// The public half of the key app updates are signed with (Ed25519, base64). The private half stays on
/// the publisher's laptop (~/.config/kinora/ota-key). Written by `scripts/kinora-publish --init`; the
/// server needs the same value as KINORA_OTA_PUBKEY.
enum OtaKey {
  static let publicKey = "QgCabKOBkxif43NemxvqBq97cys2EWW/YhVnCg1skFw="
}
