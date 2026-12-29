use super::proto::*;
use aes::Aes256;
use cbc::cipher::{BlockModeDecrypt, BlockModeEncrypt, KeyIvInit, block_padding::Pkcs7};
use hkdf::Hkdf;
use hmac::{Hmac, KeyInit, Mac};
use p256::elliptic_curve::Generate;
use p256::{PublicKey, ecdh::EphemeralSecret, elliptic_curve::sec1::ToSec1Point};
use prost::Message;
use rand::Rng;
use sha2::{Digest, Sha256, Sha512};

type HmacSha256 = Hmac<Sha256>;
type AesEnc = cbc::Encryptor<Aes256>;
type AesDec = cbc::Decryptor<Aes256>;

#[derive(Debug, thiserror::Error)]
pub enum Error {
    #[error("invalid UKEY2 message: {0}")]
    Protocol(&'static str),
    #[error("cryptographic verification failed")]
    Crypto,
    #[error(transparent)]
    Decode(#[from] prost::DecodeError),
    #[error(transparent)]
    Encode(#[from] prost::EncodeError),
}
#[derive(Clone)]
pub struct SessionKeys {
    pub send_enc: [u8; 32],
    pub send_mac: [u8; 32],
    pub recv_enc: [u8; 32],
    pub recv_mac: [u8; 32],
    pub pin: String,
}
pub struct ServerHandshake {
    secret: EphemeralSecret,
    client_init: Vec<u8>,
    server_init: Vec<u8>,
    commitment: Vec<u8>,
}

fn encode<M: Message>(m: &M) -> Result<Vec<u8>, Error> {
    // Pre-size the buffer. Without this, encoding a 256 KiB payload grew the
    // vector through several reallocations and copied the whole chunk each
    // time, which showed up as CPU cost on every Quick Share frame.
    let mut b = Vec::with_capacity(m.encoded_len());
    m.encode(&mut b)?;
    Ok(b)
}
fn public_bytes(pk: &PublicKey) -> Vec<u8> {
    let ep = pk.to_sec1_point(false);
    let b = ep.as_bytes();
    encode(&GenericPublicKey {
        key_type: Some(PublicKeyType::EcP256 as i32),
        ec: Some(EcP256PublicKey {
            x: Some(b[1..33].to_vec()),
            y: Some(b[33..65].to_vec()),
        }),
    })
    .expect("protobuf encoding")
}
fn parse_public(b: &[u8]) -> Result<PublicKey, Error> {
    let p = GenericPublicKey::decode(b)?;
    let e = p.ec.ok_or(Error::Protocol("missing EC public key"))?;
    let (x, y) = (
        e.x.ok_or(Error::Protocol("missing X"))?,
        e.y.ok_or(Error::Protocol("missing Y"))?,
    );
    if x.len() > 32 || y.len() > 32 {
        return Err(Error::Protocol("invalid P-256 point"));
    };
    let mut sec = vec![4];
    sec.extend(std::iter::repeat_n(0, 32 - x.len()));
    sec.extend(x);
    sec.extend(std::iter::repeat_n(0, 32 - y.len()));
    sec.extend(y);
    PublicKey::from_sec1_bytes(&sec).map_err(|_| Error::Crypto)
}
fn hkdf(ikm: &[u8], salt: &[u8], info: &[u8]) -> [u8; 32] {
    let h = Hkdf::<Sha256>::new(Some(salt), ikm);
    let mut o = [0; 32];
    h.expand(info, &mut o).expect("fixed HKDF length");
    o
}
fn pin(auth: &[u8]) -> String {
    let mut hash: i32 = 0;
    let mut multiplier: i32 = 1;
    for &b in auth {
        hash = (hash + (b as i8 as i32) * multiplier) % 9973;
        multiplier = (multiplier * 31) % 9973;
    }
    format!("{:04}", hash.unsigned_abs())
}
fn keys(shared: &[u8], ci: &[u8], si: &[u8], server: bool) -> SessionKeys {
    let mut info = ci.to_vec();
    info.extend(si);
    let auth = hkdf(shared, b"UKEY2 v1 auth", &info);
    let next = hkdf(shared, b"UKEY2 v1 next", &info);
    let salt = Sha256::digest(b"D2D");
    let c = hkdf(&next, &salt, b"client");
    let s = hkdf(&next, &salt, b"server");
    let salt = Sha256::digest(b"SecureMessage");
    let ce = hkdf(&c, &salt, b"ENC:2");
    let cm = hkdf(&c, &salt, b"SIG:1");
    let se = hkdf(&s, &salt, b"ENC:2");
    let sm = hkdf(&s, &salt, b"SIG:1");
    if server {
        SessionKeys {
            send_enc: se,
            send_mac: sm,
            recv_enc: ce,
            recv_mac: cm,
            pin: pin(&auth),
        }
    } else {
        SessionKeys {
            send_enc: ce,
            send_mac: cm,
            recv_enc: se,
            recv_mac: sm,
            pin: pin(&auth),
        }
    }
}
impl ServerHandshake {
    pub fn accept(raw: &[u8]) -> Result<(Self, Vec<u8>), Error> {
        let m = Ukey2Message::decode(raw)?;
        if m.message_type != Some(UkeyType::ClientInit as i32) {
            return Err(Error::Protocol("expected ClientInit"));
        };
        let ci = ClientInit::decode(
            m.message_data
                .as_deref()
                .ok_or(Error::Protocol("missing init"))?,
        )?;
        let c = ci
            .commitments
            .into_iter()
            .find(|x| x.cipher == Some(HandshakeCipher::P256Sha512 as i32))
            .ok_or(Error::Protocol("P256 unavailable"))?
            .commitment
            .ok_or(Error::Protocol("missing commitment"))?;
        let mut rng = rand::rng();
        let secret = EphemeralSecret::try_generate_from_rng(&mut rng).expect("OS RNG");
        let public = PublicKey::from(&secret);
        let mut random = [0; 32];
        rand::rng().fill_bytes(&mut random);
        let init = ServerInit {
            version: Some(1),
            random: Some(random.to_vec()),
            cipher: Some(HandshakeCipher::P256Sha512 as i32),
            public_key: Some(public_bytes(&public)),
        };
        let raw_server = encode(&Ukey2Message {
            message_type: Some(UkeyType::ServerInit as i32),
            message_data: Some(encode(&init)?),
        })?;
        Ok((
            Self {
                secret,
                client_init: raw.to_vec(),
                server_init: raw_server.clone(),
                commitment: c,
            },
            raw_server,
        ))
    }
    pub fn finish(self, raw: &[u8]) -> Result<SessionKeys, Error> {
        if self.commitment != Sha512::digest(raw).as_slice() {
            return Err(Error::Crypto);
        }
        let m = Ukey2Message::decode(raw)?;
        if m.message_type != Some(UkeyType::ClientFinish as i32) {
            return Err(Error::Protocol("expected ClientFinish"));
        };
        let cf = ClientFinish::decode(
            m.message_data
                .as_deref()
                .ok_or(Error::Protocol("missing finish"))?,
        )?;
        let peer = parse_public(
            cf.public_key
                .as_deref()
                .ok_or(Error::Protocol("missing finish key"))?,
        )?;
        let shared = self.secret.diffie_hellman(&peer);
        let material = Sha256::digest(shared.raw_secret_bytes());
        Ok(keys(&material, &self.client_init, &self.server_init, true))
    }
}
pub fn seal(keys: &SessionKeys, sequence: i32, payload: &[u8]) -> Result<Vec<u8>, Error> {
    let d = encode(&DeviceToDeviceMessage {
        message: Some(payload.to_vec()),
        sequence_number: Some(sequence),
    })?;
    let mut iv = [0; 16];
    rand::rng().fill_bytes(&mut iv);
    let body = AesEnc::new((&keys.send_enc).into(), (&iv).into()).encrypt_padded_vec::<Pkcs7>(&d);
    let metadata = encode(&GcmMetadata {
        r#type: Some(GcmType::DeviceToDeviceMessage as i32),
        version: Some(1),
    })?;
    let hab = encode(&HeaderAndBody {
        header: Header {
            signature_scheme: SigScheme::HmacSha256 as i32,
            encryption_scheme: EncScheme::Aes256Cbc as i32,
            iv: Some(iv.to_vec()),
            public_metadata: Some(metadata),
        },
        body,
    })?;
    let mut mac = HmacSha256::new_from_slice(&keys.send_mac).expect("key length");
    mac.update(&hab);
    encode(&SecureMessage {
        header_and_body: hab,
        signature: mac.finalize().into_bytes().to_vec(),
    })
}
pub fn open(keys: &SessionKeys, sequence: i32, raw: &[u8]) -> Result<Vec<u8>, Error> {
    let sm = SecureMessage::decode(raw)?;
    let mut mac = HmacSha256::new_from_slice(&keys.recv_mac).expect("key length");
    mac.update(&sm.header_and_body);
    mac.verify_slice(&sm.signature).map_err(|_| Error::Crypto)?;
    let h = HeaderAndBody::decode(sm.header_and_body.as_slice())?;
    let metadata = GcmMetadata::decode(
        h.header
            .public_metadata
            .as_deref()
            .ok_or(Error::Protocol("missing GCM metadata"))?,
    )?;
    if metadata.r#type != Some(GcmType::DeviceToDeviceMessage as i32) || metadata.version != Some(1)
    {
        return Err(Error::Protocol("unexpected GCM metadata"));
    };
    let iv = h.header.iv.ok_or(Error::Protocol("missing IV"))?;
    let plain = AesDec::new_from_slices(&keys.recv_enc, &iv)
        .map_err(|_| Error::Crypto)?
        .decrypt_padded_vec::<Pkcs7>(&h.body)
        .map_err(|_| Error::Crypto)?;
    let d = DeviceToDeviceMessage::decode(plain.as_slice())?;
    if d.sequence_number != Some(sequence) {
        return Err(Error::Protocol("wrong sequence"));
    };
    d.message.ok_or(Error::Protocol("missing payload"))
}

/// Client half of the UKEY2 handshake.
///
/// The receiver is a server, so the ship build uses this from the outbound
/// Quick Share sender. The loopback integration test drives the protocol with
/// the same implementation, which keeps the initiator and responder in sync.
pub struct ClientHandshake {
    secret: EphemeralSecret,
    client_init: Vec<u8>,
    finish: Vec<u8>,
}

impl ClientHandshake {
    pub fn start() -> Result<Self, Error> {
        let mut rng = rand::rng();
        let secret = EphemeralSecret::try_generate_from_rng(&mut rng).expect("OS RNG");
        let public = PublicKey::from(&secret);
        let finish = encode(&Ukey2Message {
            message_type: Some(UkeyType::ClientFinish as i32),
            message_data: Some(encode(&ClientFinish {
                public_key: Some(public_bytes(&public)),
            })?),
        })?;
        let mut random = [0u8; 32];
        rand::rng().fill_bytes(&mut random);
        let client_init = encode(&Ukey2Message {
            message_type: Some(UkeyType::ClientInit as i32),
            message_data: Some(encode(&ClientInit {
                version: Some(1),
                random: Some(random.to_vec()),
                commitments: vec![CipherCommitment {
                    cipher: Some(HandshakeCipher::P256Sha512 as i32),
                    commitment: Some(Sha512::digest(&finish).to_vec()),
                }],
                next_protocol: Some("AES_256_CBC-HMAC_SHA256".into()),
            })?),
        })?;
        Ok(Self {
            secret,
            client_init,
            finish,
        })
    }

    pub fn init(&self) -> &[u8] {
        &self.client_init
    }
    pub fn finish(&self) -> &[u8] {
        &self.finish
    }

    pub fn derive(&self, raw_server_init: &[u8]) -> Result<SessionKeys, Error> {
        let message = Ukey2Message::decode(raw_server_init)?;
        if message.message_type != Some(UkeyType::ServerInit as i32) {
            return Err(Error::Protocol("expected ServerInit"));
        }
        let init = ServerInit::decode(
            message
                .message_data
                .as_deref()
                .ok_or(Error::Protocol("missing server init"))?,
        )?;
        let peer = parse_public(
            init.public_key
                .as_deref()
                .ok_or(Error::Protocol("missing server key"))?,
        )?;
        let shared = self.secret.diffie_hellman(&peer);
        let material = Sha256::digest(shared.raw_secret_bytes());
        Ok(keys(&material, &self.client_init, raw_server_init, false))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn server_rejects_modified_finish_commitment() {
        let mut rng = rand::rng();
        let secret = EphemeralSecret::try_generate_from_rng(&mut rng).expect("OS RNG");
        let pubkey = PublicKey::from(&secret);
        let finish = encode(&Ukey2Message {
            message_type: Some(UkeyType::ClientFinish as i32),
            message_data: Some(
                encode(&ClientFinish {
                    public_key: Some(public_bytes(&pubkey)),
                })
                .unwrap(),
            ),
        })
        .unwrap();
        let init = encode(&Ukey2Message {
            message_type: Some(UkeyType::ClientInit as i32),
            message_data: Some(
                encode(&ClientInit {
                    version: Some(1),
                    random: Some(vec![1; 32]),
                    commitments: vec![CipherCommitment {
                        cipher: Some(100),
                        commitment: Some(Sha512::digest(&finish).to_vec()),
                    }],
                    next_protocol: Some("AES_256_CBC-HMAC_SHA256".into()),
                })
                .unwrap(),
            ),
        })
        .unwrap();
        let (server, _) = ServerHandshake::accept(&init).unwrap();
        let mut bad = finish;
        bad[0] ^= 1;
        assert!(server.finish(&bad).is_err());
    }
    #[test]
    fn secure_message_round_trip_and_tamper() {
        let k = SessionKeys {
            send_enc: [1; 32],
            send_mac: [2; 32],
            recv_enc: [1; 32],
            recv_mac: [2; 32],
            pin: "1234".into(),
        };
        let m = seal(&k, 1, b"hello").unwrap();
        assert_eq!(open(&k, 1, &m).unwrap(), b"hello");
        let mut bad = m;
        *bad.last_mut().unwrap() ^= 1;
        assert!(open(&k, 1, &bad).is_err());
    }
    #[test]
    fn secure_message_declares_d2d_metadata() {
        let k = SessionKeys {
            send_enc: [1; 32],
            send_mac: [2; 32],
            recv_enc: [1; 32],
            recv_mac: [2; 32],
            pin: "1234".into(),
        };
        let raw = seal(&k, 1, b"x").unwrap();
        let sm = SecureMessage::decode(raw.as_slice()).unwrap();
        let hab = HeaderAndBody::decode(sm.header_and_body.as_slice()).unwrap();
        let md = GcmMetadata::decode(hab.header.public_metadata.unwrap().as_slice()).unwrap();
        assert_eq!(md.r#type, Some(GcmType::DeviceToDeviceMessage as i32));
        assert_eq!(md.version, Some(1));
    }
    #[test]
    fn server_and_client_derive_mirrored_keys() {
        let s = keys(b"shared", b"client-init", b"server-init", true);
        let c = keys(b"shared", b"client-init", b"server-init", false);
        assert_eq!(s.send_enc, c.recv_enc);
        assert_eq!(s.send_mac, c.recv_mac);
        assert_eq!(s.recv_enc, c.send_enc);
        assert_eq!(s.recv_mac, c.send_mac);
        assert_eq!(s.pin, c.pin);
    }
}
