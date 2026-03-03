use rs_merkle::{algorithms::Sha256, Hasher, MerkleProof, MerkleTree};

pub fn build_merkle_tree(leaves: &[[u8; 32]]) -> MerkleTree<Sha256> {
    let hashed_leaves: Vec<[u8; 32]> = leaves.iter().map(|leaf| Sha256::hash(leaf)).collect();
    MerkleTree::<Sha256>::from_leaves(&hashed_leaves)
}

pub fn merkle_root(leaves: &[[u8; 32]]) -> Option<[u8; 32]> {
    if leaves.is_empty() {
        return None;
    }
    let tree = build_merkle_tree(leaves);
    tree.root().map(|r| {
        let mut root = [0u8; 32];
        root.copy_from_slice(&r);
        root
    })
}

pub fn merkle_proof(leaves: &[[u8; 32]], index: usize) -> Option<Vec<[u8; 32]>> {
    if index >= leaves.len() {
        return None;
    }
    let tree = build_merkle_tree(leaves);
    let proof = tree.proof(&[index]);
    let proof_hashes = proof.proof_hashes().to_vec();
    Some(
        proof_hashes
            .iter()
            .map(|h| {
                let mut hash = [0u8; 32];
                hash.copy_from_slice(h);
                hash
            })
            .collect(),
    )
}

pub fn verify_proof(
    root: &[u8; 32],
    leaf: &[u8; 32],
    proof_hashes: &[[u8; 32]],
    index: usize,
    total_leaves: usize,
) -> bool {
    let leaf_hash = Sha256::hash(leaf);
    let proof = MerkleProof::<Sha256>::new(proof_hashes.to_vec());
    proof.verify(*root, &[index], &[leaf_hash], total_leaves)
}

#[cfg(test)]
mod tests {
    use super::*;
    use sha3::{Digest, Keccak256};

    fn test_leaf(data: &[u8]) -> [u8; 32] {
        Keccak256::digest(data).into()
    }

    #[test]
    fn merkle_root_and_proof_roundtrip() {
        let leaves: Vec<[u8; 32]> = (0..4).map(|i| test_leaf(&[i])).collect();
        let root = merkle_root(&leaves).unwrap();
        let proof = merkle_proof(&leaves, 2).unwrap();
        assert!(verify_proof(&root, &leaves[2], &proof, 2, leaves.len()));
    }

    #[test]
    fn empty_leaves_returns_none() {
        assert!(merkle_root(&[]).is_none());
    }
}
