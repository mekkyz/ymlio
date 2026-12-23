// The choice in the header of the website. A script of its own, so that it runs before the first paint.
try {
  const theme = localStorage.getItem("starlight-theme");
  if (theme) document.documentElement.dataset.theme = theme;
} catch {
  // a browser without storage follows the system
}
// a part of the start page, which has a header of its own
if (parent !== window) {
  document.documentElement.classList.add("inside");
  document.head.append(Object.assign(document.createElement("base"), { target: "_parent" }));
}
