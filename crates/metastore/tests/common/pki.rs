//! Throwaway mutual-TLS material for agent tests: one CA, a server
//! certificate for 127.0.0.1/localhost and client certificates whose CN is
//! the agent identity. Files go to a fresh temporary directory.

use std::path::PathBuf;

use rcgen::{
    BasicConstraints, CertificateParams, DnType, ExtendedKeyUsagePurpose, IsCa, Issuer, KeyPair,
    KeyUsagePurpose,
};

pub struct Pem {
    pub cert: String,
    pub key: String,
}

pub struct Pki {
    pub dir: PathBuf,
    pub ca_pem: String,
    ca_params: CertificateParams,
    ca_key: KeyPair,
}

impl Pki {
    pub fn new() -> Pki {
        let dir = std::env::temp_dir().join(format!("lake-pki-{}", uuid::Uuid::new_v4().simple()));
        std::fs::create_dir_all(&dir).unwrap();
        let ca_key = KeyPair::generate().unwrap();
        let mut ca_params = CertificateParams::new(Vec::<String>::new()).unwrap();
        ca_params.is_ca = IsCa::Ca(BasicConstraints::Unconstrained);
        ca_params
            .distinguished_name
            .push(DnType::CommonName, "lake test ca");
        ca_params.key_usages = vec![KeyUsagePurpose::KeyCertSign, KeyUsagePurpose::CrlSign];
        let ca_pem = ca_params.self_signed(&ca_key).unwrap().pem();
        Pki {
            dir,
            ca_pem,
            ca_params,
            ca_key,
        }
    }

    fn leaf(&self, cn: &str, sans: Vec<String>, usage: ExtendedKeyUsagePurpose) -> Pem {
        let key = KeyPair::generate().unwrap();
        let mut params = CertificateParams::new(sans).unwrap();
        params.distinguished_name.push(DnType::CommonName, cn);
        params.extended_key_usages = vec![usage];
        let issuer = Issuer::from_params(&self.ca_params, &self.ca_key);
        let cert = params.signed_by(&key, &issuer).unwrap();
        Pem {
            cert: cert.pem(),
            key: key.serialize_pem(),
        }
    }

    pub fn client(&self, cn: &str) -> Pem {
        self.leaf(cn, vec![], ExtendedKeyUsagePurpose::ClientAuth)
    }

    /// Write the server certificate, its key and the CA; returns their paths.
    pub fn server_files(&self) -> (String, String, String) {
        let sans = vec!["localhost".to_string(), "127.0.0.1".to_string()];
        let pem = self.leaf("lake-metastore", sans, ExtendedKeyUsagePurpose::ServerAuth);
        let write = |name: &str, body: &str| {
            let path = self.dir.join(name);
            std::fs::write(&path, body).unwrap();
            path.display().to_string()
        };
        (
            write("server.pem", &pem.cert),
            write("server.key", &pem.key),
            write("ca.pem", &self.ca_pem),
        )
    }
}

impl Drop for Pki {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}
