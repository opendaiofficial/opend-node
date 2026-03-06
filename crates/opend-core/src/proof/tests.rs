/// Comprehensive tests for the proof system: canonical hashing, Merkle trees,
/// execution tracing, cost attestation, and receipt building.
#[cfg(test)]
mod canonical_tests {
    use crate::proof::canonical::canonical_hash;
    use serde_json::json;

    #[test]
    fn deterministic_across_key_order() {
        let v1 = json!({"z": 1, "a": 2, "m": 3});
        let v2 = json!({"a": 2, "m": 3, "z": 1});
        let v3 = json!({"m": 3, "z": 1, "a": 2});
        let h1 = canonical_hash(&v1).unwrap();
        let h2 = canonical_hash(&v2).unwrap();
        let h3 = canonical_hash(&v3).unwrap();
        assert_eq!(h1, h2);
        assert_eq!(h2, h3);
    }

    #[test]
    fn different_values_produce_different_hashes() {
        let h1 = canonical_hash(&json!({"a": 1})).unwrap();
        let h2 = canonical_hash(&json!({"a": 2})).unwrap();
        assert_ne!(h1, h2);
    }

    #[test]
    fn nested_objects_are_deterministic() {
        let v1 = json!({"outer": {"z": 3, "a": 1}, "b": 2});
        let v2 = json!({"b": 2, "outer": {"a": 1, "z": 3}});
        assert_eq!(canonical_hash(&v1).unwrap(), canonical_hash(&v2).unwrap());
    }

    #[test]
    fn arrays_preserve_order() {
        let h1 = canonical_hash(&json!([1, 2, 3])).unwrap();
        let h2 = canonical_hash(&json!([3, 2, 1])).unwrap();
        assert_ne!(h1, h2);
    }

    #[test]
    fn hash_is_32_bytes() {
        let h = canonical_hash(&json!({"test": true})).unwrap();
        assert_eq!(h.len(), 32);
    }

    #[test]
    fn empty_object_hashes_consistently() {
        let h1 = canonical_hash(&json!({})).unwrap();
        let h2 = canonical_hash(&json!({})).unwrap();
        assert_eq!(h1, h2);
    }

    #[test]
    fn null_value_hashes() {
        let h = canonical_hash(&json!(null)).unwrap();
        assert_eq!(h.len(), 32);
    }
}

#[cfg(test)]
mod merkle_tests {
    use crate::proof::merkle::{merkle_proof, merkle_root, verify_proof};
    use sha3::{Digest, Keccak256};

    fn leaf(data: &[u8]) -> [u8; 32] {
        Keccak256::digest(data).into()
    }

    #[test]
    fn single_leaf_tree() {
        let leaves = vec![leaf(b"only")];
        let root = merkle_root(&leaves).unwrap();
        let proof = merkle_proof(&leaves, 0).unwrap();
        assert!(verify_proof(&root, &leaves[0], &proof, 0, 1));
    }

    #[test]
    fn four_leaf_tree_all_indices() {
        let leaves: Vec<[u8; 32]> = (0..4u8).map(|i| leaf(&[i])).collect();
        let root = merkle_root(&leaves).unwrap();
        for i in 0..4 {
            let proof = merkle_proof(&leaves, i).unwrap();
            assert!(verify_proof(&root, &leaves[i], &proof, i, leaves.len()));
        }
    }

    #[test]
    fn different_leaves_produce_different_roots() {
        let leaves1: Vec<[u8; 32]> = vec![leaf(b"a"), leaf(b"b")];
        let leaves2: Vec<[u8; 32]> = vec![leaf(b"c"), leaf(b"d")];
        let r1 = merkle_root(&leaves1).unwrap();
        let r2 = merkle_root(&leaves2).unwrap();
        assert_ne!(r1, r2);
    }

    #[test]
    fn empty_leaves_returns_none() {
        assert!(merkle_root(&[]).is_none());
    }

    #[test]
    fn out_of_bounds_proof_returns_none() {
        let leaves = vec![leaf(b"x")];
        assert!(merkle_proof(&leaves, 5).is_none());
    }

    #[test]
    fn tampered_leaf_fails_verification() {
        let leaves: Vec<[u8; 32]> = (0..4u8).map(|i| leaf(&[i])).collect();
        let root = merkle_root(&leaves).unwrap();
        let proof = merkle_proof(&leaves, 1).unwrap();
        let tampered = leaf(b"tampered");
        assert!(!verify_proof(&root, &tampered, &proof, 1, leaves.len()));
    }

    #[test]
    fn odd_number_of_leaves() {
        let leaves: Vec<[u8; 32]> = (0..7u8).map(|i| leaf(&[i])).collect();
        let root = merkle_root(&leaves).unwrap();
        for i in 0..7 {
            let proof = merkle_proof(&leaves, i).unwrap();
            assert!(verify_proof(&root, &leaves[i], &proof, i, leaves.len()));
        }
    }
}

#[cfg(test)]
mod identity_tests {
    use crate::identity::NodeIdentity;
    use k256::ecdsa::SigningKey;
    use sha3::{Digest, Keccak256};

    #[test]
    fn sign_verify_roundtrip() {
        let key = SigningKey::random(&mut rand::thread_rng());
        let identity = NodeIdentity::from_signing_key(key);
        let hash: [u8; 32] = Keccak256::digest(b"test message").into();
        let sig = identity.sign(&hash).unwrap();
        let recovered = NodeIdentity::verify(&hash, &sig).unwrap();
        assert_eq!(recovered, *identity.node_id());
    }

    #[test]
    fn different_messages_produce_different_signatures() {
        let key = SigningKey::random(&mut rand::thread_rng());
        let identity = NodeIdentity::from_signing_key(key);
        let h1: [u8; 32] = Keccak256::digest(b"msg1").into();
        let h2: [u8; 32] = Keccak256::digest(b"msg2").into();
        let sig1 = identity.sign(&h1).unwrap();
        let sig2 = identity.sign(&h2).unwrap();
        assert_ne!(sig1, sig2);
    }

    #[test]
    fn wrong_message_recovers_wrong_node_id() {
        let key = SigningKey::random(&mut rand::thread_rng());
        let identity = NodeIdentity::from_signing_key(key);
        let h1: [u8; 32] = Keccak256::digest(b"correct").into();
        let h2: [u8; 32] = Keccak256::digest(b"wrong").into();
        let sig = identity.sign(&h1).unwrap();
        let recovered = NodeIdentity::verify(&h2, &sig).unwrap();
        assert_ne!(recovered, *identity.node_id());
    }

    #[test]
    fn node_id_is_20_bytes() {
        let key = SigningKey::random(&mut rand::thread_rng());
        let identity = NodeIdentity::from_signing_key(key);
        assert_eq!(identity.node_id().len(), 20);
    }

    #[test]
    fn node_id_hex_is_40_chars() {
        let key = SigningKey::random(&mut rand::thread_rng());
        let identity = NodeIdentity::from_signing_key(key);
        assert_eq!(identity.node_id_hex().len(), 40);
    }

    #[test]
    fn load_or_generate_creates_and_reloads() {
        let dir = std::env::temp_dir().join("opend_test_identity");
        let _ = std::fs::create_dir_all(&dir);
        let key_file = dir.join("test_node.key");
        let _ = std::fs::remove_file(&key_file);

        let id1 = NodeIdentity::load_or_generate(&key_file).unwrap();
        let id2 = NodeIdentity::load_or_generate(&key_file).unwrap();
        assert_eq!(id1.node_id(), id2.node_id());

        let _ = std::fs::remove_dir_all(&dir);
    }
}

#[cfg(test)]
mod tracer_tests {
    use crate::proof::tracer::ExecutionTracer;

    #[test]
    fn records_tool_calls() {
        let tracer = ExecutionTracer::new();
        tracer.record_tool_call(
            "shell",
            &serde_json::json!({"cmd": "ls"}),
            "output",
            true,
            50,
        );
        tracer.record_tool_call(
            "file_read",
            &serde_json::json!({"path": "x"}),
            "contents",
            true,
            10,
        );
        let entries = tracer.finalize();
        assert_eq!(entries.len(), 2);
        assert_eq!(entries[0].seq, 0);
        assert_eq!(entries[1].seq, 1);
        assert_eq!(entries[0].name, "shell");
    }

    #[test]
    fn records_llm_calls() {
        let tracer = ExecutionTracer::new();
        tracer.record_llm_call("gpt-4o", 100, 50, "response text", 2000);
        let entries = tracer.finalize();
        assert_eq!(entries.len(), 1);
        assert_eq!(entries[0].name, "gpt-4o");
    }

    #[test]
    fn trace_hashes_are_deterministic() {
        let t1 = ExecutionTracer::new();
        let t2 = ExecutionTracer::new();
        let args = serde_json::json!({"x": 1});
        t1.record_tool_call("test", &args, "out", true, 10);
        t2.record_tool_call("test", &args, "out", true, 10);
        assert_eq!(t1.trace_hashes().len(), 1);
        assert_eq!(t1.trace_hashes()[0], t2.trace_hashes()[0]);
    }

    #[test]
    fn empty_tracer_has_no_entries() {
        let tracer = ExecutionTracer::new();
        assert!(tracer.finalize().is_empty());
        assert!(tracer.trace_hashes().is_empty());
    }
}

#[cfg(test)]
mod cost_tests {
    use crate::proof::cost::CostAttestor;

    #[test]
    fn records_llm_and_tool_calls() {
        let attestor = CostAttestor::new();
        attestor.record_llm_call("gpt-4o", 1000, 500);
        attestor.record_llm_call("gpt-4o", 200, 100);
        attestor.record_tool_call();
        attestor.record_tool_call();

        let att = attestor.finalize();
        assert_eq!(att.total_llm_input_tokens, 1200);
        assert_eq!(att.total_llm_output_tokens, 600);
        assert_eq!(att.total_tool_calls, 2);
        assert_eq!(att.model_costs.len(), 1);
        assert_eq!(att.model_costs[0].model, "gpt-4o");
        assert!(att.total_cost_microdollars > 0);
    }

    #[test]
    fn multiple_models_tracked_separately() {
        let attestor = CostAttestor::new();
        attestor.record_llm_call("gpt-4o", 500, 200);
        attestor.record_llm_call("claude-sonnet", 300, 150);

        let att = attestor.finalize();
        assert_eq!(att.model_costs.len(), 2);
        assert_eq!(att.total_llm_input_tokens, 800);
        assert_eq!(att.total_llm_output_tokens, 350);
    }

    #[test]
    fn empty_attestor_has_zero_costs() {
        let attestor = CostAttestor::new();
        let att = attestor.finalize();
        assert_eq!(att.total_llm_input_tokens, 0);
        assert_eq!(att.total_llm_output_tokens, 0);
        assert_eq!(att.total_tool_calls, 0);
        assert_eq!(att.total_cost_microdollars, 0);
    }

    #[test]
    fn evidence_hash_is_32_bytes() {
        let attestor = CostAttestor::new();
        attestor.record_llm_call("gpt-4o", 100, 50);
        let att = attestor.finalize();
        assert_eq!(att.provider_evidence_hash.len(), 32);
    }
}

#[cfg(test)]
mod receipt_tests {
    use crate::identity::NodeIdentity;
    use crate::proof::receipt::ReceiptBuilder;
    use crate::types::{CostAttestation, TaskId};
    use k256::ecdsa::SigningKey;

    fn make_identity() -> NodeIdentity {
        let key = SigningKey::random(&mut rand::thread_rng());
        NodeIdentity::from_signing_key(key)
    }

    #[test]
    fn build_sign_verify() {
        let identity = make_identity();
        let task_id = TaskId::new([42u8; 32]);

        let signed = ReceiptBuilder::new(&task_id, identity.node_id())
            .result(&serde_json::json!({"answer": "42"}))
            .timestamps(1000, 2000)
            .sign(&identity)
            .unwrap();

        assert_eq!(signed.receipt.task_id, [42u8; 32]);
        assert_eq!(signed.receipt.node_id, *identity.node_id());

        let recovered = signed.verify().unwrap();
        assert_eq!(recovered, *identity.node_id());
    }

    #[test]
    fn receipt_hash_stability() {
        let identity = make_identity();
        let task_id = TaskId::new([1u8; 32]);
        let result = serde_json::json!({"key": "value"});

        let r1 = ReceiptBuilder::new(&task_id, identity.node_id())
            .result(&result)
            .timestamps(100, 200)
            .sign(&identity)
            .unwrap();

        let r2 = ReceiptBuilder::new(&task_id, identity.node_id())
            .result(&result)
            .timestamps(100, 200)
            .sign(&identity)
            .unwrap();

        assert_eq!(r1.receipt_hash, r2.receipt_hash);
    }

    #[test]
    fn different_results_produce_different_hashes() {
        let identity = make_identity();
        let task_id = TaskId::new([1u8; 32]);

        let r1 = ReceiptBuilder::new(&task_id, identity.node_id())
            .result(&serde_json::json!({"a": 1}))
            .timestamps(100, 200)
            .sign(&identity)
            .unwrap();

        let r2 = ReceiptBuilder::new(&task_id, identity.node_id())
            .result(&serde_json::json!({"a": 2}))
            .timestamps(100, 200)
            .sign(&identity)
            .unwrap();

        assert_ne!(r1.receipt_hash, r2.receipt_hash);
    }

    #[test]
    fn receipt_with_full_cost_attestation() {
        let identity = make_identity();
        let task_id = TaskId::new([5u8; 32]);

        let cost = CostAttestation {
            total_llm_input_tokens: 1500,
            total_llm_output_tokens: 800,
            total_tool_calls: 3,
            total_compute_ms: 5000,
            total_cost_microdollars: 15000,
            model_costs: vec![],
            provider_evidence_hash: [99u8; 32],
        };

        let signed = ReceiptBuilder::new(&task_id, identity.node_id())
            .result(&serde_json::json!("done"))
            .cost(cost)
            .trace([7u8; 32], 5)
            .timestamps(1000, 6000)
            .sign(&identity)
            .unwrap();

        assert_eq!(signed.receipt.cost_attestation.total_llm_input_tokens, 1500);
        assert_eq!(signed.receipt.trace_count, 5);
        let recovered = signed.verify().unwrap();
        assert_eq!(recovered, *identity.node_id());
    }

    #[test]
    fn tampered_receipt_fails_verification() {
        let identity = make_identity();
        let task_id = TaskId::new([1u8; 32]);

        let mut signed = ReceiptBuilder::new(&task_id, identity.node_id())
            .result(&serde_json::json!("ok"))
            .timestamps(100, 200)
            .sign(&identity)
            .unwrap();

        signed.receipt.finished_at = 999;
        assert!(signed.verify().is_err());
    }
}

#[cfg(test)]
mod types_tests {
    use crate::types::{ExecuteRequest, ProviderSpec, TaskId, TaskState};

    #[test]
    fn task_id_hex_encoding() {
        let id = TaskId::new([0xab; 32]);
        let hex = id.to_hex();
        assert_eq!(hex.len(), 64);
        assert!(hex.chars().all(|c| c.is_ascii_hexdigit()));
        assert!(hex.starts_with("ab"));
    }

    #[test]
    fn task_id_display() {
        let id = TaskId::new([0x01; 32]);
        let display = format!("{id}");
        assert!(display.starts_with("0x"));
        assert_eq!(display.len(), 66);
    }

    #[test]
    fn task_state_display() {
        assert_eq!(format!("{}", TaskState::Received), "received");
        assert_eq!(format!("{}", TaskState::Executing), "executing");
        assert_eq!(format!("{}", TaskState::Completed), "completed");
        assert_eq!(
            format!(
                "{}",
                TaskState::Failed {
                    error: "x".into(),
                    retryable: true
                }
            ),
            "failed"
        );
    }

    #[test]
    fn execute_request_serialization() {
        let req = ExecuteRequest {
            agent: "test-agent".into(),
            intent: "do something".into(),
            inputs: serde_json::json!({"key": "value"}),
            provider: ProviderSpec {
                provider_type: "openai".into(),
                model: "gpt-4o".into(),
                api_key: "sk-test".into(),
                base_url: None,
            },
            idempotency_key: Some("idem-123".into()),
            memory_key: None,
            memory_signature: None,
            memory_owner_pubkey: None,
            tools: None,
            policy: None,
            memory: None,
            temperature: None,
            system_prompt: None,
            skills: None,
        };
        let json = serde_json::to_string(&req).unwrap();
        let parsed: ExecuteRequest = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed.agent, "test-agent");
        assert_eq!(parsed.provider.model, "gpt-4o");
        assert_eq!(parsed.idempotency_key.as_deref(), Some("idem-123"));
    }

    #[test]
    fn signed_receipt_serialization_roundtrip() {
        use crate::types::{CostAttestation, ExecutionReceipt, SignedReceipt};

        let receipt = ExecutionReceipt {
            version: 1,
            task_id: [1u8; 32],
            task_spec_hash: [2u8; 32],
            policy_hash: [3u8; 32],
            result_hash: [4u8; 32],
            trace_root: [5u8; 32],
            trace_count: 10,
            cost_attestation: CostAttestation {
                total_llm_input_tokens: 100,
                total_llm_output_tokens: 50,
                total_tool_calls: 2,
                total_compute_ms: 3000,
                total_cost_microdollars: 5000,
                model_costs: vec![],
                provider_evidence_hash: [6u8; 32],
            },
            started_at: 1000,
            finished_at: 4000,
            node_id: [7u8; 20],
            receipt_seq: 0,
            prev_receipt_hash: [0u8; 32],
        };

        let signed = SignedReceipt {
            receipt,
            receipt_hash: [8u8; 32],
            node_sig: [9u8; 65],
        };

        let json = serde_json::to_string(&signed).unwrap();
        let parsed: SignedReceipt = serde_json::from_str(&json).unwrap();
        assert_eq!(parsed.receipt.version, 1);
        assert_eq!(parsed.receipt.trace_count, 10);
        assert_eq!(parsed.receipt_hash, [8u8; 32]);
    }
}
