class Confq < Formula
  desc "Change YAML, JSON and TOML files without touching anything else in them"
  homepage "https://confq.dev"
  license all_of: ["MIT", "Apache-2.0"]

  on_macos do
    on_arm do
      url "https://github.com/mekkyz/confq/releases/download/v1.7.0/confq-1.7.0-darwin-aarch64.tar.gz"
      sha256 "9e611a144fd27eee055bae900cd19f803ee2bdd7eee1fe7de1ec29abe9a690d7"
    end
    on_intel do
      url "https://github.com/mekkyz/confq/releases/download/v1.7.0/confq-1.7.0-darwin-x86_64.tar.gz"
      sha256 "2fb3c6f348ed842e4798d6d44899b189c18703c1c521b4beb37bdf2e949d363d"
    end
  end

  on_linux do
    on_arm do
      url "https://github.com/mekkyz/confq/releases/download/v1.7.0/confq-1.7.0-linux-aarch64.tar.gz"
      sha256 "127b01d389a5fac065a2760b184bc9371f5388be4aa8b226d90b957c8657aa60"
    end
    on_intel do
      url "https://github.com/mekkyz/confq/releases/download/v1.7.0/confq-1.7.0-linux-x86_64.tar.gz"
      sha256 "c43901c8193f669c1f7f31827e60b40b731fbc461854997e1bf7b2bf93f069c7"
    end
  end

  def install
    bin.install "confq"
    man1.install Dir["man/confq*.gz"]
    bash_completion.install "completion/confq.bash" => "confq"
    zsh_completion.install "completion/_confq"
    fish_completion.install "completion/confq.fish"
    doc.install "schemas", "THIRD-PARTY-LICENSES"
  end

  test do
    assert_match version.to_s, shell_output("#{bin}/confq --version")
  end
end
