# Check and change YAML, JSON and TOML files in GitLab

A job with confq finds broken files and values that programs read differently, and the merge request shows which findings are new.

Add this to `.gitlab-ci.yml`:

<!-- file: .gitlab-ci.yml -->
```yaml
lint-yaml:
  image: ghcr.io/mekkyz/confq:1.7.1-alpine
  rules:
    - if: $CI_PIPELINE_SOURCE == "merge_request_event"
    - if: $CI_COMMIT_BRANCH == $CI_DEFAULT_BRANCH
  script:
    - confq lint --format gitlab --exclude vendor,node_modules . > gl-code-quality-report.json
  artifacts:
    reports:
      codequality: gl-code-quality-report.json
```

- The job also runs for the default branch, because GitLab compares the two reports. Lines above a finding do not make it a new one.
- It fails if there is a finding. If your files still have old ones, add `allow_failure: {exit_codes: 1}`. A file that cannot be opened
  gives 2 and still stops the pipeline.
- The `.` means all `.yml` and `.yaml` files. For others, add a pattern such as `'**/*.json'` or `'**/*.toml'`.
- Start it at the top of the repository, because GitLab wants the paths from there. `--ignore boolean-word` turns a [rule](lint.md) off.
- If your runner cannot load images from `ghcr.io`, take `image: python:3-alpine` and `before_script: [pip install confq-cli==1.7.1]`.

For Kubernetes, Compose or your own schema, a second job with `confq validate --format gitlab k8s > gl-code-quality-report.json` finds
[keys and values that do not fit](commands/confq-validate.md).

If `compose.yml` and its [parts](way-back.md) are both in git, `confq check compose.yml services --at services --no-values` in a job finds out
if somebody changed only one of them. With `--no-values`, the log has only the paths, because a value could be a password.

GitLab shows the list in every tier, and the marks beside the changed lines only in Ultimate.

## Change an image version

This job writes a new version into `compose.yml` and commits it. It runs if the pipeline gets the variable `TAG`, by hand under "New
pipeline" or from the pipeline that has built the image:

<!-- file: .gitlab-ci.yml -->
```yaml
new-image:
  image: ghcr.io/mekkyz/confq:1.7.1-alpine
  rules:
    - if: $TAG
  before_script:
    - apk add --no-cache git
    - git config user.name confq
    - git config user.email confq@example.org
  script:
    - confq set compose.yml services.web.image "ghcr.io/shop/web:$TAG"
    - git diff --quiet || git commit -am "web $TAG"
    - git push "$CI_REPOSITORY_URL" "HEAD:$CI_COMMIT_BRANCH"
```

Only one line of the file changes, and its comments stay. If it has this version already, nothing is committed.
[Change the image version](image-versions.md) shows the same for Kubernetes and for many images.

GitLab refuses the push until you allow it once: Settings, CI/CD, "Job token permissions", "Allow Git push requests to the repository". Such a
push starts no pipeline. If one has to start, push with a
[project access token](https://docs.gitlab.com/user/project/settings/project_access_tokens/).

## Merge without a needless conflict

git has a conflict if two branches change lines next to each other. [`confq merge`](merge.md) looks at the entries and takes both changes.
The merge button of GitLab does not use it, but this job does. It gets a button in the merge request and takes the target branch over into
yours:

<!-- file: .gitlab-ci.yml -->
```yaml
merge-yaml:
  image: ghcr.io/mekkyz/confq:1.7.1-alpine
  rules:
    - if: $CI_PIPELINE_SOURCE == "merge_request_event"
      when: manual
      allow_failure: true
  variables:
    GIT_DEPTH: "0" # git needs the commit that both branches come from
  before_script:
    - apk add --no-cache git
    - git config user.name confq
    - git config user.email confq@example.org
  script:
    - confq merge --install
    - git fetch "$CI_REPOSITORY_URL" "$CI_MERGE_REQUEST_TARGET_BRANCH_NAME"
    - git merge FETCH_HEAD -m "Merge $CI_MERGE_REQUEST_TARGET_BRANCH_NAME"
    - git push "$CI_REPOSITORY_URL" "HEAD:$CI_MERGE_REQUEST_SOURCE_BRANCH_NAME"
```

If both sides changed the same value, the job fails, nothing is pushed, and you have to choose. The push needs the same permission as above.

---

Next: [the same check before every commit](github-actions.md#before-a-commit)
