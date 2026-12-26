class Confq < Formula
  desc "Change YAML, JSON and TOML files without touching anything else in them"
  homepage "https://confq.dev"
  license all_of: ["MIT", "Apache-2.0"]

  on_macos do
    on_arm do
      url "https://github.com/mekkyz/confq/releases/download/v1.7.1/confq-1.7.1-darwin-aarch64.tar.gz"
      sha256 "659550c76d5ba29a29b88bcb12b4cfc5336644f0b1e16e33fa639610666ebdb7"
    end
    on_intel do
      url "https://github.com/mekkyz/confq/releases/download/v1.7.1/confq-1.7.1-darwin-x86_64.tar.gz"
      sha256 "e6c0110b893c7792325ebf0d8f34507c0afe4062c6d66a1725eb7f796f1e462c"
    end
  end

  on_linux do
    on_arm do
      url "https://github.com/mekkyz/confq/releases/download/v1.7.1/confq-1.7.1-linux-aarch64.tar.gz"
      sha256 "dd4686539c226988115019adf1e5b8f1f923968aff566932ceb613288ac3075d"
    end
    on_intel do
      url "https://github.com/mekkyz/confq/releases/download/v1.7.1/confq-1.7.1-linux-x86_64.tar.gz"
      sha256 "1c7e237a3406426aa281edd63466a9543c5f79c38193ad286e82ad2a1e8e6d4e"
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
