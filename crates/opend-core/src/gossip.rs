use std::sync::Arc;

use anyhow::Result;
use dashmap::DashMap;
use serde::{Deserialize, Serialize};

use crate::crypto;
use crate::identity::NodeIdentity;
use crate::store::memory_store::{MemoryEntry, MemoryStore};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MemoryAnnouncement {
    pub agent_id: String,
    pub version: u64,
    #[serde(with = "hex_bytes32")]
    pub blob_hash: [u8; 32],
    #[serde(with = "hex_bytes65")]
    pub owner_signature: [u8; 65],
    #[serde(with = "hex_bytes33")]
    pub owner_pubkey: [u8; 33],
    pub source_node_id: String,
    pub timestamp: u64,
}

#[derive(Debug, Clone)]
pub struct PeerEndpoint {
    pub url: String,
    pub node_id: Option<String>,
}

pub struct GossipService {
    memory_store: Arc<dyn MemoryStore>,
    identity: Arc<NodeIdentity>,
    peers: Arc<DashMap<String, PeerEndpoint>>,
    router_url: Option<String>,
    client: reqwest::Client,
}

impl GossipService {
    pub fn new(
        memory_store: Arc<dyn MemoryStore>,
        identity: Arc<NodeIdentity>,
        router_url: Option<String>,
    ) -> Self {
        Self {
            memory_store,
            identity,
            peers: Arc::new(DashMap::new()),
            router_url,
            client: reqwest::Client::new(),
        }
    }

    /// Announce a new memory version to all known peers.
    pub async fn announce_memory(&self, entry: &MemoryEntry) {
        let announcement = MemoryAnnouncement {
            agent_id: entry.agent_id.clone(),
            version: entry.version,
            blob_hash: entry.blob_hash,
            owner_signature: entry.owner_signature,
            owner_pubkey: entry.owner_pubkey,
            source_node_id: self.identity.node_id_hex(),
            timestamp: chrono::Utc::now().timestamp_millis() as u64,
        };

        let body = match serde_json::to_value(&announcement) {
            Ok(v) => v,
            Err(e) => {
                tracing::error!(error = %e, "Failed to serialize announcement");
                return;
            }
        };

        for peer in self.peers.iter() {
            let url = format!("{}/rpc", peer.url);
            let rpc_body = serde_json::json!({
                "jsonrpc": "2.0",
                "id": 1,
                "method": "opend_announceMemory",
                "params": body,
            });

            let client = self.client.clone();
            let url_clone = url.clone();
            tokio::spawn(async move {
                if let Err(e) = client
                    .post(&url_clone)
                    .json(&rpc_body)
                    .timeout(std::time::Duration::from_secs(5))
                    .send()
                    .await
                {
                    tracing::debug!(peer = %url_clone, error = %e, "Failed to announce memory to peer");
                }
            });
        }
    }

    /// Handle an incoming memory announcement from a peer.
    pub async fn handle_announcement(
        &self,
        announcement: MemoryAnnouncement,
        owner_pubkey: &[u8; 33],
    ) -> Result<bool> {
        let existing = self
            .memory_store
            .get_latest(&announcement.agent_id)
            .await?;

        if let Some(ref entry) = existing {
            if announcement.version <= entry.version {
                return Ok(false);
            }
        }

        let sig_valid = crypto::verify_memory_signature(
            &announcement.agent_id,
            announcement.version,
            &announcement.blob_hash,
            &announcement.owner_signature,
            owner_pubkey,
        )?;

        if !sig_valid {
            anyhow::bail!("Invalid owner signature in memory announcement");
        }

        Ok(true)
    }

    /// Sync a memory blob from a specific peer.
    pub async fn sync_from_peer(
        &self,
        peer_url: &str,
        agent_id: &str,
        version: u64,
        expected_hash: &[u8; 32],
        owner_pubkey: &[u8; 33],
        owner_signature: &[u8; 65],
    ) -> Result<()> {
        let rpc_body = serde_json::json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "opend_getMemory",
            "params": { "agent_id": agent_id, "version": version },
        });

        let resp = self
            .client
            .post(format!("{peer_url}/rpc"))
            .json(&rpc_body)
            .timeout(std::time::Duration::from_secs(30))
            .send()
            .await?
            .json::<serde_json::Value>()
            .await?;

        let blob_b64 = resp["result"]["encrypted_blob"]
            .as_str()
            .ok_or_else(|| anyhow::anyhow!("No encrypted_blob in response"))?;

        let blob = base64::Engine::decode(&base64::engine::general_purpose::STANDARD, blob_b64)?;

        let actual_hash = crypto::sha256(&blob);
        if &actual_hash != expected_hash {
            anyhow::bail!("Blob hash mismatch: expected != actual");
        }

        let entry = MemoryEntry {
            agent_id: agent_id.to_string(),
            version,
            encrypted_blob: blob,
            blob_hash: actual_hash,
            owner_pubkey: *owner_pubkey,
            owner_signature: *owner_signature,
            created_at: chrono::Utc::now().to_rfc3339(),
        };

        self.memory_store.put(entry).await?;
        Ok(())
    }

    /// Refresh peer list from the router.
    pub async fn refresh_peers(&self) {
        let router_url = match &self.router_url {
            Some(url) => url.clone(),
            None => return,
        };

        let resp = self
            .client
            .get(format!("{router_url}/nodes"))
            .timeout(std::time::Duration::from_secs(5))
            .send()
            .await;

        match resp {
            Ok(r) => match r.json::<Vec<serde_json::Value>>().await {
                Ok(nodes) => {
                    for node in nodes {
                        if let (Some(url), node_id) = (
                            node["endpoint"].as_str(),
                            node["node_id"].as_str().map(String::from),
                        ) {
                            let my_id = self.identity.node_id_hex();
                            if node_id.as_deref() != Some(&my_id) {
                                self.peers.insert(
                                    url.to_string(),
                                    PeerEndpoint {
                                        url: url.to_string(),
                                        node_id,
                                    },
                                );
                            }
                        }
                    }
                }
                Err(e) => tracing::debug!(error = %e, "Failed to parse peer list"),
            },
            Err(e) => tracing::debug!(error = %e, "Failed to fetch peer list from router"),
        }
    }

    /// Resolve the RPC URL for a peer given its node_id.
    pub fn resolve_peer_url(&self, source_node_id: &str) -> Option<String> {
        for peer in self.peers.iter() {
            if peer.node_id.as_deref() == Some(source_node_id) {
                return Some(peer.url.clone());
            }
        }
        None
    }

    /// Spawn periodic anti-entropy task that compares memory versions with random peers.
    pub fn spawn_anti_entropy(self: &Arc<Self>) {
        let service = Arc::clone(self);
        tokio::spawn(async move {
            let mut interval = tokio::time::interval(std::time::Duration::from_secs(60));
            loop {
                interval.tick().await;
                service.refresh_peers().await;
                if let Err(e) = service.run_anti_entropy().await {
                    tracing::debug!(error = %e, "Anti-entropy cycle failed");
                }
            }
        });
    }

    async fn run_anti_entropy(&self) -> Result<()> {
        let peers: Vec<PeerEndpoint> = self.peers.iter().map(|e| e.value().clone()).collect();
        if peers.is_empty() {
            return Ok(());
        }

        use rand::seq::SliceRandom;
        let peer = peers.choose(&mut rand::thread_rng()).unwrap();

        let rpc_body = serde_json::json!({
            "jsonrpc": "2.0",
            "id": 1,
            "method": "opend_memoryDigest",
            "params": {},
        });

        let resp = self.client
            .post(format!("{}/rpc", peer.url))
            .json(&rpc_body)
            .timeout(std::time::Duration::from_secs(10))
            .send()
            .await?
            .json::<serde_json::Value>()
            .await?;

        let remote_versions = match resp.get("result").and_then(|r| r.get("versions")) {
            Some(v) => v,
            None => return Ok(()),
        };

        let remote_map: std::collections::HashMap<String, u64> = match serde_json::from_value(remote_versions.clone()) {
            Ok(m) => m,
            Err(_) => return Ok(()),
        };

        let local_versions = self.memory_store.get_all_versions().await?;

        for (agent_id, remote_ver) in &remote_map {
            let local_ver = local_versions.get(agent_id).copied().unwrap_or(0);
            if *remote_ver > local_ver {
                let get_body = serde_json::json!({
                    "jsonrpc": "2.0",
                    "id": 1,
                    "method": "opend_getMemory",
                    "params": { "agent_id": agent_id },
                });

                let mem_resp = match self.client
                    .post(format!("{}/rpc", peer.url))
                    .json(&get_body)
                    .timeout(std::time::Duration::from_secs(30))
                    .send()
                    .await
                {
                    Ok(r) => r.json::<serde_json::Value>().await.unwrap_or_default(),
                    Err(_) => continue,
                };

                let result = match mem_resp.get("result") {
                    Some(r) => r,
                    None => continue,
                };

                let blob_b64 = match result.get("encrypted_blob").and_then(|v| v.as_str()) {
                    Some(b) => b,
                    None => continue,
                };
                let blob = match base64::Engine::decode(&base64::engine::general_purpose::STANDARD, blob_b64) {
                    Ok(b) => b,
                    Err(_) => continue,
                };
                let version = result.get("version").and_then(|v| v.as_u64()).unwrap_or(0);
                let blob_hash_hex = result.get("blob_hash").and_then(|v| v.as_str()).unwrap_or("");
                let pubkey_hex = result.get("owner_pubkey").and_then(|v| v.as_str()).unwrap_or("");
                let sig_hex = result.get("owner_signature").and_then(|v| v.as_str()).unwrap_or("");

                let owner_pubkey = match hex_decode_fixed::<33>(pubkey_hex) {
                    Some(k) => k,
                    None => continue,
                };
                let owner_signature = match hex_decode_fixed::<65>(sig_hex) {
                    Some(s) => s,
                    None => continue,
                };
                let expected_hash = match hex_decode_fixed::<32>(blob_hash_hex) {
                    Some(h) => h,
                    None => continue,
                };

                let actual_hash = crypto::sha256(&blob);
                if actual_hash != expected_hash {
                    tracing::warn!(agent_id, "Anti-entropy blob hash mismatch, skipping");
                    continue;
                }

                if let Ok(true) = crypto::verify_memory_signature(
                    agent_id, version, &actual_hash, &owner_signature, &owner_pubkey,
                ) {
                    let entry = MemoryEntry {
                        agent_id: agent_id.clone(),
                        version,
                        encrypted_blob: blob,
                        blob_hash: actual_hash,
                        owner_pubkey,
                        owner_signature,
                        created_at: String::new(),
                    };
                    if let Err(e) = self.memory_store.put(entry).await {
                        tracing::warn!(agent_id, error = %e, "Anti-entropy store failed");
                    } else {
                        tracing::debug!(agent_id, version, "Anti-entropy synced memory from peer");
                    }
                }
            }
        }

        Ok(())
    }
}

mod hex_bytes32 {
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    pub fn serialize<S: Serializer>(bytes: &[u8; 32], serializer: S) -> Result<S::Ok, S::Error> {
        let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
        hex.serialize(serializer)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<[u8; 32], D::Error> {
        let hex = String::deserialize(deserializer)?;
        let bytes: Vec<u8> = (0..hex.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap_or(0))
            .collect();
        let mut arr = [0u8; 32];
        let len = bytes.len().min(32);
        arr[..len].copy_from_slice(&bytes[..len]);
        Ok(arr)
    }
}

mod hex_bytes33 {
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    pub fn serialize<S: Serializer>(bytes: &[u8; 33], serializer: S) -> Result<S::Ok, S::Error> {
        let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
        hex.serialize(serializer)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<[u8; 33], D::Error> {
        let hex = String::deserialize(deserializer)?;
        let bytes: Vec<u8> = (0..hex.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap_or(0))
            .collect();
        let mut arr = [0u8; 33];
        let len = bytes.len().min(33);
        arr[..len].copy_from_slice(&bytes[..len]);
        Ok(arr)
    }
}

mod hex_bytes65 {
    use serde::{Deserialize, Deserializer, Serialize, Serializer};

    pub fn serialize<S: Serializer>(bytes: &[u8; 65], serializer: S) -> Result<S::Ok, S::Error> {
        let hex: String = bytes.iter().map(|b| format!("{b:02x}")).collect();
        hex.serialize(serializer)
    }

    pub fn deserialize<'de, D: Deserializer<'de>>(deserializer: D) -> Result<[u8; 65], D::Error> {
        let hex = String::deserialize(deserializer)?;
        let bytes: Vec<u8> = (0..hex.len())
            .step_by(2)
            .map(|i| u8::from_str_radix(&hex[i..i + 2], 16).unwrap_or(0))
            .collect();
        let mut arr = [0u8; 65];
        let len = bytes.len().min(65);
        arr[..len].copy_from_slice(&bytes[..len]);
        Ok(arr)
    }
}

fn hex_decode_fixed<const N: usize>(hex: &str) -> Option<[u8; N]> {
    let bytes: Vec<u8> = (0..hex.len())
        .step_by(2)
        .map(|i| u8::from_str_radix(&hex[i..i.saturating_add(2).min(hex.len())], 16).ok())
        .collect::<Option<Vec<_>>>()?;
    if bytes.len() != N {
        return None;
    }
    let mut arr = [0u8; N];
    arr.copy_from_slice(&bytes);
    Some(arr)
}
