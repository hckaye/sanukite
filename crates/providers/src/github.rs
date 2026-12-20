use super::*;
use base64::{Engine, engine::general_purpose::STANDARD as B64};
use std::collections::HashSet;

const API: &str = "https://api.github.com";
const COMMIT: &str = "mutation Save($input:CreateCommitOnBranchInput!) { createCommitOnBranch(input:$input) { commit { oid tree { oid } } } }";

/// A GitHub batch is committed atomically against the inspected default branch.
pub struct Edit<'a> {
    pub path: &'a str,
    pub base: Option<&'a Entry>,
    pub data: Option<&'a [u8]>,
}

impl Client {
    fn repo_url(&self) -> String {
        format!("{API}/repos/{}", self.root())
    }
    fn repo(&self) -> Result<(String, String)> {
        let repo = self.json(self.http().get(self.repo_url()))?;
        if repo["private"] != true || repo["archived"] == true {
            return Err(Error::Invalid);
        }
        let branch = text(&repo, "default_branch")?.to_owned();
        let id = repo["id"].as_u64().ok_or(Error::Incomplete)?;
        Ok((format!("github:{id}:{branch}"), branch))
    }
    pub(super) fn github_list(&self) -> Result<Listing> {
        let (id, branch) = self.repo()?;
        let head = self.json(self.http().get(format!(
            "{}/commits/{}",
            self.repo_url(),
            segment(&branch)?
        )))?;
        self.tree(
            id,
            branch,
            text(&head, "sha")?,
            text(&head["commit"]["tree"], "sha")?,
        )
    }
    fn tree(&self, id: String, branch: String, head: &str, tree: &str) -> Result<Listing> {
        let metadata = self.json(self.http().get(format!(
            "{}/git/trees/{}?recursive=1",
            self.repo_url(),
            segment(tree)?
        )))?;
        if metadata["truncated"] != false || metadata["sha"] != tree {
            return Err(Error::Incomplete);
        }
        let mut listing = Listing {
            id,
            branch,
            head: head.to_owned(),
            ..Default::default()
        };
        for node in items(&metadata, "tree")? {
            let path = text(node, "path")?;
            if !valid_path(path) {
                continue;
            }
            if node["type"] != "blob" || node["mode"] != "100644" {
                return Err(Error::Manual);
            }
            let sha = text(node, "sha")?.to_owned();
            listing.add(Entry {
                size: entry_size(node),
                path: path.into(),
                version: sha.clone(),
                id: sha,
            })?;
        }
        Ok(listing)
    }
    pub(super) fn github_read(&self, file: &Entry) -> Result<Vec<u8>> {
        Ok(self
            .send(
                self.http()
                    .get(format!(
                        "{}/git/blobs/{}",
                        self.repo_url(),
                        segment(&file.id)?
                    ))
                    .header("Accept", "application/vnd.github.raw+json"),
            )?
            .checked()?
            .bytes)
    }
    pub fn github_commit(&self, edits: &[Edit<'_>]) -> Result<Snapshot> {
        if self.provider() != Provider::Github || edits.is_empty() {
            return Err(Error::Invalid);
        }
        let mut seen = HashSet::new();
        let mut additions = Vec::new();
        let mut deletions = Vec::new();
        let mut size = 0;
        for edit in edits {
            self.require_base(edit.path, edit.base)?;
            if !seen.insert(edit.path) {
                return Err(Error::Invalid);
            }
            if let Some(data) = edit.data {
                size += data.len();
                if size > MAX_FILE {
                    return Err(Error::TooLarge);
                }
                additions.push(json!({"path":edit.path,"contents":B64.encode(data)}));
            } else if edit.base.is_some() {
                deletions.push(json!({"path":edit.path}));
            } else {
                return Err(Error::Invalid);
            }
        }
        let (id, branch) = self.repo()?;
        let listing = self.listing.borrow();
        if id != listing.id || branch != listing.branch {
            return Err(Error::Conflict);
        }
        let body = json!({"query":COMMIT,"variables":{"input":{
            "branch":{"repositoryNameWithOwner":self.root(),"branchName":branch},
            "expectedHeadOid":listing.head,"message":{"headline":"Sanukite sync"},
            "fileChanges":{"additions":additions,"deletions":deletions}
        }}});
        drop(listing);
        let result = self.json(self.http().post(format!("{API}/graphql")).json(&body))?;
        if result["errors"].as_array().is_some_and(|a| !a.is_empty()) {
            return Err(Error::Conflict);
        }
        let commit = &result["data"]["createCommitOnBranch"]["commit"];
        let updated = self.tree(
            id,
            branch,
            text(commit, "oid")?,
            text(&commit["tree"], "oid")?,
        )?;
        for edit in edits {
            if updated.files.contains_key(edit.path) != edit.data.is_some() {
                return Err(Error::Incomplete);
            }
        }
        let snapshot = updated.view();
        self.listing.replace(updated);
        Ok(snapshot)
    }
    pub(super) fn github_write(
        &self,
        path: &str,
        base: Option<&Entry>,
        data: Option<&[u8]>,
    ) -> Result<Option<Entry>> {
        self.github_commit(&[Edit { path, base, data }])?;
        Ok(self.listing.borrow().files.get(path).cloned())
    }
}
