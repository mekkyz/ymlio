# Packages for Debian and Ubuntu

```sh
sudo curl -fsSLo /etc/apt/sources.list.d/mekkyz.sources https://mekkyz.github.io/apt/mekkyz.sources
sudo apt update
sudo apt install confq
```

The release of a tool writes its version into `tools/NAME`, and this push starts the workflow. It downloads the packages from the
releases, checks that the release workflow of the tool built them, signs the source and puts it on GitHub Pages.

`test.sh` tries the source, its signature and the installation on one computer, with a throwaway key and packages from a folder. It does not
try the download, and changes no settings.
