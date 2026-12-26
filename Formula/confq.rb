class Confq < Formula
  desc "Change YAML, JSON and TOML files without touching anything else in them"
  homepage "https://confq.dev"
  license all_of: ["MIT", "Apache-2.0"]

  on_macos do
    on_arm do
      url "https://github.com/mekkyz/confq/releases/download/v1.7.2/confq-1.7.2-darwin-aarch64.tar.gz"
      sha256 "b4148a655ce15bfa3f76995a2dfcdb8c1f8ebb44ae5110246b39b45795345e4d"
    end
    on_intel do
      url "https://github.com/mekkyz/confq/releases/download/v1.7.2/confq-1.7.2-darwin-x86_64.tar.gz"
      sha256 "5bb90c9a35939a36dd94f19eafc67d02ac96f515dfef56d2068f8bd243b05390"
    end
  end

  on_linux do
    on_arm do
      url "https://github.com/mekkyz/confq/releases/download/v1.7.2/confq-1.7.2-linux-aarch64.tar.gz"
      sha256 "f4750cbe1ccde67318ea89643bd606ddac4646bc605b6f0e1cd944e143299e1f"
    end
    on_intel do
      url "https://github.com/mekkyz/confq/releases/download/v1.7.2/confq-1.7.2-linux-x86_64.tar.gz"
      sha256 "967cebae11e9857404edf38df4e22968b2b6b55683fd6f8b522c88f8815b1903"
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
