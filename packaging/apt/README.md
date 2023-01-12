# Packages for Debian and Ubuntu

```sh
sudo curl -fsSLo /etc/apt/sources.list.d/mekkyz.sources https://mekkyz.github.io/apt/mekkyz.sources
sudo apt update
sudo apt install ymlio
```

The release of each tool writes its version into a file in the folder `tools`. This starts the workflow, which loads the packages from
the releases, checks that they were built by the release workflow of their own repository, signs the list and puts everything on
GitHub Pages. `test.sh` tries all of it on one computer, with a key of its own and without changing any settings.
