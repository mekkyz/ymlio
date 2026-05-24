//! The schemas inside of ymlio, made by `packaging/schemas.py`, and the files that they are for.

use std::path::Path;

/// A schema for files with a certain name.
#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub(crate) enum BuiltIn {
    Kubernetes,
    Compose,
    Workflow,
    Action,
    GitLab,
    Chart,
    Dependabot,
}

impl BuiltIn {
    pub(crate) const ALL: [BuiltIn; 7] = [
        BuiltIn::Kubernetes,
        BuiltIn::Compose,
        BuiltIn::Workflow,
        BuiltIn::Action,
        BuiltIn::GitLab,
        BuiltIn::Chart,
        BuiltIn::Dependabot,
    ];

    pub(crate) fn text(self) -> &'static str {
        match self {
            BuiltIn::Kubernetes => include_str!("../../schemas/kubernetes.json"),
            BuiltIn::Compose => include_str!("../../schemas/compose.json"),
            BuiltIn::Workflow => include_str!("../../schemas/github-workflow.json"),
            BuiltIn::Action => include_str!("../../schemas/github-action.json"),
            BuiltIn::GitLab => include_str!("../../schemas/gitlab-ci.json"),
            BuiltIn::Chart => include_str!("../../schemas/helm-chart.json"),
            BuiltIn::Dependabot => include_str!("../../schemas/github-dependabot.json"),
        }
    }

    /// What people should know about its keys: each place in the schema on a line, and its keys below.
    pub(crate) fn texts(self) -> &'static str {
        match self {
            BuiltIn::Kubernetes => include_str!("../../schemas/kubernetes-words.txt"),
            BuiltIn::Compose => include_str!("../../schemas/compose-words.txt"),
            BuiltIn::Workflow => include_str!("../../schemas/github-workflow-words.txt"),
            BuiltIn::Action => include_str!("../../schemas/github-action-words.txt"),
            BuiltIn::GitLab => include_str!("../../schemas/gitlab-ci-words.txt"),
            BuiltIn::Chart => include_str!("../../schemas/helm-chart-words.txt"),
            BuiltIn::Dependabot => include_str!("../../schemas/github-dependabot-words.txt"),
        }
    }

    /// For the last line of the answer.
    pub(crate) fn name(self) -> &'static str {
        match self {
            BuiltIn::Kubernetes => "Kubernetes 1.31 to 1.38",
            BuiltIn::Compose => "the Compose Specification",
            BuiltIn::Workflow => "the schema for GitHub workflows",
            BuiltIn::Action => "the schema for GitHub actions",
            BuiltIn::GitLab => "the schema for GitLab CI/CD",
            BuiltIn::Chart => "the schema for Chart.yaml",
            BuiltIn::Dependabot => "the schema for Dependabot",
        }
    }

    /// The one behind an address on the internet, whatever version is there.
    pub(crate) fn of_address(address: &str) -> Option<BuiltIn> {
        let (_, place) = address.split_once("://")?;
        let name = place.rsplit('/').next()?.split(['#', '?']).next()?;
        match name.strip_suffix(".json").unwrap_or(name) {
            _ if place.contains("kubernetes-json-schema/") => Some(BuiltIn::Kubernetes),
            "compose-spec" => Some(BuiltIn::Compose),
            "github-workflow" if place.contains("schemastore") => Some(BuiltIn::Workflow),
            "github-action" if place.contains("schemastore") => Some(BuiltIn::Action),
            "gitlab-ci" if place.contains("schemastore") => Some(BuiltIn::GitLab),
            "ci" if place.ends_with("editor/schema/ci.json") => Some(BuiltIn::GitLab),
            "chart" if place.contains("schemastore") => Some(BuiltIn::Chart),
            "dependabot-2.0" if place.contains("schemastore") => Some(BuiltIn::Dependabot),
            _ => None,
        }
    }

    /// The one that the name or the folder of a file asks for. The content is no reason, because a `values.yaml` can have
    /// `services` too. But a name such as `compose-1.yml` is only enough together with a key of Compose, and an `action.yml` can belong
    /// to Ansible.
    pub(crate) fn of_file(file: &str, has_key: impl Fn(&str) -> bool) -> Option<BuiltIn> {
        const KEYS: [&str; 7] = [
            "services", "include", "networks", "volumes", "configs", "secrets", "models",
        ];
        let place = std::path::absolute(file).ok()?;
        let name = place.file_name()?.to_str()?;
        let stem = name.strip_suffix(".yml").or(name.strip_suffix(".yaml"))?;
        let is_in = |wanted: &str| place.parent().is_some_and(|folder| folder.ends_with(Path::new(wanted)));
        if is_in(".github/workflows") {
            return Some(BuiltIn::Workflow);
        }
        if stem.ends_with(".gitlab-ci") || is_in(".gitlab/ci") {
            return Some(BuiltIn::GitLab);
        }
        if name == "Chart.yaml" {
            return Some(BuiltIn::Chart);
        }
        if stem == "dependabot" && is_in(".github") {
            return Some(BuiltIn::Dependabot);
        }
        if stem == "action" {
            return has_key("runs").then_some(BuiltIn::Action);
        }
        let rest = stem.strip_prefix("docker-").unwrap_or(stem).strip_prefix("compose")?;
        let is_longer = rest.starts_with(['.', '-', '_']) && KEYS.into_iter().any(has_key);
        (rest.is_empty() || is_longer).then_some(BuiltIn::Compose)
    }
}

#[cfg(test)]
mod tests {
    use super::BuiltIn;

    #[test]
    fn the_name_or_the_folder_chooses_the_schema() {
        for (file, expected) in [
            ("compose.yml", Some(BuiltIn::Compose)),
            ("a/docker-compose.prod.yaml", Some(BuiltIn::Compose)),
            ("compose-dev.yml", Some(BuiltIn::Compose)),
            ("composer.yml", None),
            ("compose.json", None),
            ("my-compose.yml", None),
            (".github/workflows/test.yml", Some(BuiltIn::Workflow)),
            ("x/.github/workflows/compose.yaml", Some(BuiltIn::Workflow)),
            (".github/workflows/lint/action.yml", None),
            (".github/dependabot.yml", Some(BuiltIn::Dependabot)),
            ("dependabot.yml", None),
            (".gitlab-ci.yml", Some(BuiltIn::GitLab)),
            ("ci/build.gitlab-ci.yml", Some(BuiltIn::GitLab)),
            (".gitlab/ci/test.yaml", Some(BuiltIn::GitLab)),
            (".gitlab/other.yml", None),
            ("web/Chart.yaml", Some(BuiltIn::Chart)),
            ("chart.yaml", None),
            ("workflows/test.yml", None),
            ("action.yaml", None),
            ("chart/values.yaml", None),
        ] {
            assert_eq!(BuiltIn::of_file(file, |key| key == "services"), expected, "{file}");
        }
        for file in ["action.yaml", ".github/workflows/lint/action.yml"] {
            assert_eq!(BuiltIn::of_file(file, |key| key == "runs"), Some(BuiltIn::Action));
        }
        assert_eq!(BuiltIn::of_file("compose.yml", |_| false), Some(BuiltIn::Compose));
        assert_eq!(BuiltIn::of_file("compose-1.yml", |_| false), None);
    }

    #[test]
    fn known_addresses_lead_to_the_schemas_inside() {
        for (address, expected) in [
            (
                "https://json.schemastore.org/github-workflow.json",
                Some(BuiltIn::Workflow),
            ),
            ("https://www.schemastore.org/github-action", Some(BuiltIn::Action)),
            (
                "https://raw.githubusercontent.com/compose-spec/compose-spec/master/schema/compose-spec.json#",
                Some(BuiltIn::Compose),
            ),
            (
                "https://raw.githubusercontent.com/yannh/kubernetes-json-schema/master/v1.29.0/deployment-apps-v1.json",
                Some(BuiltIn::Kubernetes),
            ),
            (
                "https://gitlab.com/gitlab-org/gitlab/-/raw/master/app/assets/javascripts/editor/schema/ci.json",
                Some(BuiltIn::GitLab),
            ),
            ("https://json.schemastore.org/gitlab-ci.json", Some(BuiltIn::GitLab)),
            ("https://json.schemastore.org/chart.json", Some(BuiltIn::Chart)),
            (
                "https://www.schemastore.org/dependabot-2.0.json",
                Some(BuiltIn::Dependabot),
            ),
            ("https://json.schemastore.org/prettierrc.json", None),
            ("https://example.com/github-workflow.json", None),
        ] {
            assert_eq!(BuiltIn::of_address(address), expected, "{address}");
        }
    }
}
