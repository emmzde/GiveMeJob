use serde::{Deserialize, Serialize};
use zeroize::Zeroizing;

use super::contracts::{
    CustomApiConfiguration, EmmyConfiguration, EmmyProvider, EmmyProviderConfiguration, LlmError,
    SetCustomApiRequest,
};

// Previous releases stored the key and endpoint separately. Read that pair
// only for legacy records; new saves replace both values in one vault write.
const LEGACY_CUSTOM_KEY: &str = "custom";
const CUSTOM_API_CONFIG_TARGET: &str = "custom-config";

pub(crate) struct CustomApiCredentials {
    pub(crate) base_url: String,
    pub(crate) model: String,
    pub(crate) key: Zeroizing<String>,
}

#[derive(Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct StoredCustomApi {
    base_url: String,
    model: String,
    // None denotes a legacy record, Some("") denotes a keyless local server.
    #[serde(default)]
    key: Option<String>,
}

impl Drop for StoredCustomApi {
    fn drop(&mut self) {
        use zeroize::Zeroize;
        if let Some(key) = &mut self.key {
            key.zeroize();
        }
    }
}

impl StoredCustomApi {
    fn encode(
        request: &SetCustomApiRequest,
        current: Option<&CustomApiCredentials>,
    ) -> Result<Zeroizing<String>, LlmError> {
        request.validate()?;
        let base_url = request.base_url.trim().trim_end_matches('/');
        let key = if request.replace_key {
            request.key.trim()
        } else {
            // Never carry a saved secret over to a different endpoint, even
            // for a caller that bypasses the settings form.
            let old = current
                .filter(|value| value.base_url.trim_end_matches('/') == base_url)
                .ok_or(LlmError::InvalidRequest)?;
            old.key.as_str()
        };
        let record = Self {
            base_url: base_url.to_owned(),
            model: request.model.trim().to_owned(),
            key: Some(key.to_owned()),
        };
        let encoded = Zeroizing::new(serde_json::to_string(&record).map_err(|_| LlmError::Local)?);
        if encoded.len() > 2560 {
            return Err(LlmError::InvalidRequest);
        }
        Ok(encoded)
    }

    fn decode(
        encoded: &str,
        legacy_key: impl FnOnce() -> Result<Option<Zeroizing<String>>, LlmError>,
    ) -> Result<CustomApiCredentials, LlmError> {
        let mut record: Self =
            serde_json::from_str(encoded).map_err(|_| LlmError::InvalidRequest)?;
        super::contracts::custom_endpoint(&record.base_url)?;
        if record.model.trim().is_empty() || record.model.chars().any(char::is_control) {
            return Err(LlmError::InvalidRequest);
        }
        let key = match record.key.take() {
            Some(key) => Zeroizing::new(key),
            None => legacy_key()?.unwrap_or_else(|| Zeroizing::new(String::new())),
        };
        Ok(CustomApiCredentials {
            base_url: std::mem::take(&mut record.base_url),
            model: std::mem::take(&mut record.model),
            key,
        })
    }
}

pub(crate) trait CredentialSource: Send + Sync {
    fn key_for(&self, provider: EmmyProvider) -> Result<Option<Zeroizing<String>>, LlmError>;
    fn configuration(&self) -> Result<EmmyConfiguration, LlmError>;

    fn custom_api(&self) -> Result<Option<CustomApiCredentials>, LlmError> {
        Ok(None)
    }
}

#[derive(Clone, Default)]
pub(crate) struct CredentialManager;

impl CredentialManager {
    pub(crate) fn set_byok(&self, provider: EmmyProvider, key: &str) -> Result<(), LlmError> {
        if provider == EmmyProvider::Custom {
            return Err(LlmError::InvalidRequest);
        }
        platform::write(provider, key)
    }

    pub(crate) fn clear_byok(&self, provider: EmmyProvider) -> Result<(), LlmError> {
        if provider == EmmyProvider::Custom {
            return Err(LlmError::InvalidRequest);
        }
        platform::delete(provider)
    }

    pub(crate) fn configuration(&self) -> Result<EmmyConfiguration, LlmError> {
        <Self as CredentialSource>::configuration(self)
    }

    pub(crate) fn set_custom_api(&self, request: &SetCustomApiRequest) -> Result<(), LlmError> {
        let current = if request.replace_key {
            None
        } else {
            self.custom_api()?
        };
        let encoded = StoredCustomApi::encode(request, current.as_ref())?;
        platform::write_named(CUSTOM_API_CONFIG_TARGET, &encoded)?;
        platform::delete_named(LEGACY_CUSTOM_KEY)
    }

    pub(crate) fn clear_custom_api(&self) -> Result<(), LlmError> {
        platform::delete_named(LEGACY_CUSTOM_KEY)?;
        platform::delete_named(CUSTOM_API_CONFIG_TARGET)
    }
}

impl CredentialSource for CredentialManager {
    fn key_for(&self, provider: EmmyProvider) -> Result<Option<Zeroizing<String>>, LlmError> {
        if provider == EmmyProvider::Custom {
            return Ok(self.custom_api()?.map(|custom| custom.key));
        }
        platform::read(provider)
    }

    fn configuration(&self) -> Result<EmmyConfiguration, LlmError> {
        let providers = EmmyProvider::ALL
            .into_iter()
            .map(|provider| {
                let byok_configured = platform::read(provider)?.is_some();
                Ok(EmmyProviderConfiguration {
                    provider,
                    configured: byok_configured,
                    byok_configured,
                    // Retain the IPC field for existing clients, not the old key source.
                    demo_available: false,
                })
            })
            .collect::<Result<Vec<_>, LlmError>>()?;
        let (custom_api, available) = match self.custom_api() {
            Ok(Some(custom)) => (
                Some(CustomApiConfiguration {
                    base_url: custom.base_url,
                    model: custom.model,
                    key_configured: !custom.key.is_empty(),
                }),
                true,
            ),
            Ok(None) => (None, providers.iter().any(|provider| provider.configured)),
            // An unsafe legacy address may contain private parameters. Do not
            // expose it or fall back to cloud providers. Allow reset/replacement.
            Err(LlmError::InvalidRequest) => (
                Some(CustomApiConfiguration {
                    base_url: String::new(),
                    model: String::new(),
                    key_configured: false,
                }),
                false,
            ),
            Err(error) => return Err(error),
        };
        Ok(EmmyConfiguration {
            available,
            providers,
            custom_api,
        })
    }

    fn custom_api(&self) -> Result<Option<CustomApiCredentials>, LlmError> {
        platform::read_named(CUSTOM_API_CONFIG_TARGET)?
            .map(|encoded| {
                StoredCustomApi::decode(encoded.as_str(), || {
                    platform::read_named(LEGACY_CUSTOM_KEY)
                })
            })
            .transpose()
    }
}

#[cfg(test)]
mod release_tests {
    use super::*;

    #[test]
    fn public_release_binds_the_custom_secret_to_its_endpoint_without_touching_the_vault() {
        let legacy = StoredCustomApi::decode(
            r#"{"baseUrl":"https://api.example.test/v1","model":"local"}"#,
            || Ok(Some(Zeroizing::new("synthetic-key".into()))),
        )
        .expect("valid previous settings");
        let mut request = SetCustomApiRequest {
            base_url: "https://api.example.test/v1/".into(),
            model: "updated".into(),
            key: String::new(),
            replace_key: false,
        };
        let encoded = StoredCustomApi::encode(&request, Some(&legacy)).unwrap();
        let saved =
            StoredCustomApi::decode(&encoded, || panic!("must not read legacy key")).unwrap();
        assert_eq!(saved.key.as_str(), "synthetic-key");
        assert_eq!(saved.model, "updated");
        request.base_url = "https://other.example.test/v1".into();
        assert!(matches!(
            StoredCustomApi::encode(&request, Some(&legacy)),
            Err(LlmError::InvalidRequest)
        ));
        request.replace_key = true;
        let encoded = StoredCustomApi::encode(&request, Some(&legacy)).unwrap();
        let saved =
            StoredCustomApi::decode(&encoded, || panic!("must not revive legacy key")).unwrap();
        assert!(saved.key.is_empty());
        assert!(StoredCustomApi::decode(
            r#"{"baseUrl":"http://public.example.test/v1","model":"local"}"#,
            || panic!("blocked before key lookup")
        )
        .is_err());
    }
}

#[cfg(windows)]
mod platform {
    use std::{ffi::c_void, ptr};

    use windows_sys::Win32::{
        Foundation::{GetLastError, ERROR_NOT_FOUND},
        Security::Credentials::{
            CredDeleteW, CredFree, CredReadW, CredWriteW, CREDENTIALW, CRED_PERSIST_LOCAL_MACHINE,
            CRED_TYPE_GENERIC,
        },
    };
    use zeroize::Zeroizing;

    use super::{EmmyProvider, LlmError};

    fn wide(value: &str) -> Vec<u16> {
        value.encode_utf16().chain(Some(0)).collect()
    }

    fn target(provider: EmmyProvider) -> Vec<u16> {
        wide(&format!("GiveMeJob!/Emmy/{}", provider.as_str()))
    }

    fn named_target(name: &str) -> Vec<u16> {
        wide(&format!("GiveMeJob!/Emmy/{name}"))
    }

    pub(super) fn write(provider: EmmyProvider, key: &str) -> Result<(), LlmError> {
        let mut target_name = target(provider);
        write_target(&mut target_name, key)
    }

    pub(super) fn write_named(name: &str, value: &str) -> Result<(), LlmError> {
        let mut target_name = named_target(name);
        write_target(&mut target_name, value)
    }

    fn write_target(target_name: &mut [u16], key: &str) -> Result<(), LlmError> {
        let mut username = wide("GiveMeJob!");
        let blob_size = u32::try_from(key.len()).map_err(|_| LlmError::InvalidRequest)?;
        let credential = CREDENTIALW {
            Type: CRED_TYPE_GENERIC,
            TargetName: target_name.as_mut_ptr(),
            CredentialBlobSize: blob_size,
            CredentialBlob: key.as_bytes().as_ptr().cast_mut(),
            Persist: CRED_PERSIST_LOCAL_MACHINE,
            UserName: username.as_mut_ptr(),
            ..CREDENTIALW::default()
        };
        // SAFETY: all pointers reference live buffers for the duration of CredWriteW;
        // Credential Manager copies the generic credential before returning.
        let written = unsafe { CredWriteW(&credential, 0) };
        if written == 0 {
            Err(LlmError::Local)
        } else {
            Ok(())
        }
    }

    pub(super) fn read(provider: EmmyProvider) -> Result<Option<Zeroizing<String>>, LlmError> {
        let target_name = target(provider);
        read_target(&target_name)
    }

    pub(super) fn read_named(name: &str) -> Result<Option<Zeroizing<String>>, LlmError> {
        read_target(&named_target(name))
    }

    fn read_target(target_name: &[u16]) -> Result<Option<Zeroizing<String>>, LlmError> {
        let mut raw: *mut CREDENTIALW = ptr::null_mut();
        // SAFETY: target_name is null-terminated and raw is a valid out pointer.
        let read = unsafe { CredReadW(target_name.as_ptr(), CRED_TYPE_GENERIC, 0, &mut raw) };
        if read == 0 {
            // SAFETY: GetLastError is read immediately after the failed Win32 call.
            return if unsafe { GetLastError() } == ERROR_NOT_FOUND {
                Ok(None)
            } else {
                Err(LlmError::Local)
            };
        }
        if raw.is_null() {
            return Err(LlmError::Local);
        }

        // SAFETY: CredReadW returned one allocated CREDENTIALW block. Its blob is valid
        // until CredFree; bytes are copied before the guard is dropped.
        let bytes = Zeroizing::new(unsafe {
            let credential = &*raw;
            if credential.CredentialBlob.is_null() || credential.CredentialBlobSize == 0 {
                Vec::new()
            } else {
                std::slice::from_raw_parts(
                    credential.CredentialBlob,
                    credential.CredentialBlobSize as usize,
                )
                .to_vec()
            }
        });
        // SAFETY: the credential block remains owned by this function. Clear the
        // provider key in the Win32 temporary allocation before releasing it once.
        unsafe {
            let credential = &mut *raw;
            if !credential.CredentialBlob.is_null() && credential.CredentialBlobSize > 0 {
                ptr::write_bytes(
                    credential.CredentialBlob,
                    0,
                    credential.CredentialBlobSize as usize,
                );
            }
            CredFree(raw.cast::<c_void>());
        }

        if bytes.is_empty() {
            return Ok(None);
        }
        std::str::from_utf8(bytes.as_slice())
            .map(|value| Zeroizing::new(value.to_owned()))
            .map(Some)
            .map_err(|_| LlmError::Local)
    }

    pub(super) fn delete(provider: EmmyProvider) -> Result<(), LlmError> {
        let target_name = target(provider);
        delete_target(&target_name)
    }

    pub(super) fn delete_named(name: &str) -> Result<(), LlmError> {
        delete_target(&named_target(name))
    }

    fn delete_target(target_name: &[u16]) -> Result<(), LlmError> {
        // SAFETY: target_name is a live null-terminated UTF-16 buffer.
        let deleted = unsafe { CredDeleteW(target_name.as_ptr(), CRED_TYPE_GENERIC, 0) };
        if deleted != 0 {
            return Ok(());
        }
        // SAFETY: GetLastError is read immediately after the failed Win32 call.
        if unsafe { GetLastError() } == ERROR_NOT_FOUND {
            Ok(())
        } else {
            Err(LlmError::Local)
        }
    }

    #[cfg(test)]
    mod tests {
        use std::time::{SystemTime, UNIX_EPOCH};

        use super::{delete_target, read_target, wide, write_target};

        struct Cleanup(Vec<u16>);

        impl Drop for Cleanup {
            fn drop(&mut self) {
                let _ = delete_target(&self.0);
            }
        }

        #[test]
        #[ignore = "opt-in Windows Credential Manager integration test"]
        fn credential_manager_round_trip_uses_an_isolated_target() {
            let nonce = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_nanos();
            let mut cleanup = Cleanup(wide(&format!(
                "GiveMeJob!/Emmy/Test/{}/{nonce}",
                std::process::id()
            )));
            let sentinel = "m4-credential-manager-smoke";

            write_target(&mut cleanup.0, sentinel).expect("test credential should write");
            let loaded = read_target(&cleanup.0)
                .expect("test credential should read")
                .expect("test credential should exist");
            assert_eq!(loaded.as_str(), sentinel);
            drop(loaded);
            delete_target(&cleanup.0).expect("test credential should delete");
            assert_eq!(
                read_target(&cleanup.0).expect("deleted target should remain readable"),
                None
            );
        }
    }
}

#[cfg(not(windows))]
mod platform {
    use zeroize::Zeroizing;

    use super::{EmmyProvider, LlmError};

    pub(super) fn write(_provider: EmmyProvider, _key: &str) -> Result<(), LlmError> {
        Err(LlmError::Unavailable)
    }

    pub(super) fn read(_provider: EmmyProvider) -> Result<Option<Zeroizing<String>>, LlmError> {
        Ok(None)
    }

    pub(super) fn delete(_provider: EmmyProvider) -> Result<(), LlmError> {
        Ok(())
    }

    pub(super) fn write_named(_name: &str, _value: &str) -> Result<(), LlmError> {
        Err(LlmError::Unavailable)
    }

    pub(super) fn read_named(_name: &str) -> Result<Option<Zeroizing<String>>, LlmError> {
        Ok(None)
    }

    pub(super) fn delete_named(_name: &str) -> Result<(), LlmError> {
        Ok(())
    }
}

#[cfg(test)]
pub(crate) mod tests_support {
    use std::{collections::HashMap, sync::Mutex};

    use zeroize::Zeroizing;

    use super::{
        CredentialSource, CustomApiConfiguration, CustomApiCredentials, EmmyConfiguration,
        EmmyProvider, EmmyProviderConfiguration, LlmError,
    };

    #[derive(Default)]
    pub(crate) struct FakeCredentials {
        keys: Mutex<HashMap<EmmyProvider, String>>,
        custom: Mutex<Option<(String, String, String)>>,
    }

    impl FakeCredentials {
        pub(crate) fn configured() -> Self {
            Self {
                keys: Mutex::new(HashMap::from([
                    (EmmyProvider::Groq, "fake-groq-key".to_owned()),
                    (EmmyProvider::Gemini, "fake-gemini-key".to_owned()),
                    (EmmyProvider::Openrouter, "fake-openrouter-key".to_owned()),
                    (EmmyProvider::Cerebras, "fake-cerebras-key".to_owned()),
                ])),
                custom: Mutex::new(None),
            }
        }

        pub(crate) fn with_custom(base_url: &str, model: &str, key: &str) -> Self {
            Self {
                keys: Mutex::new(HashMap::new()),
                custom: Mutex::new(Some((
                    base_url.to_owned(),
                    model.to_owned(),
                    key.to_owned(),
                ))),
            }
        }
    }

    impl CredentialSource for FakeCredentials {
        fn key_for(&self, provider: EmmyProvider) -> Result<Option<Zeroizing<String>>, LlmError> {
            let keys = self.keys.lock().map_err(|_| LlmError::Local)?;
            Ok(keys.get(&provider).cloned().map(Zeroizing::new))
        }

        fn configuration(&self) -> Result<EmmyConfiguration, LlmError> {
            let keys = self.keys.lock().map_err(|_| LlmError::Local)?;
            let providers = EmmyProvider::ALL
                .into_iter()
                .map(|provider| EmmyProviderConfiguration {
                    provider,
                    configured: keys.contains_key(&provider),
                    byok_configured: keys.contains_key(&provider),
                    demo_available: false,
                })
                .collect::<Vec<_>>();
            Ok(EmmyConfiguration {
                available: self.custom.lock().map_err(|_| LlmError::Local)?.is_some()
                    || providers.iter().any(|provider| provider.configured),
                providers,
                custom_api: self
                    .custom
                    .lock()
                    .map_err(|_| LlmError::Local)?
                    .as_ref()
                    .map(|(base_url, model, key)| CustomApiConfiguration {
                        base_url: base_url.clone(),
                        model: model.clone(),
                        key_configured: !key.is_empty(),
                    }),
            })
        }

        fn custom_api(&self) -> Result<Option<CustomApiCredentials>, LlmError> {
            Ok(self
                .custom
                .lock()
                .map_err(|_| LlmError::Local)?
                .as_ref()
                .map(|(base_url, model, key)| CustomApiCredentials {
                    base_url: base_url.clone(),
                    model: model.clone(),
                    key: Zeroizing::new(key.clone()),
                }))
        }
    }
}
