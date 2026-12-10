// Progressive enhancement only: the page reads completely without this file.

const tiers = {
  full: {tier: "Full support", tierClass: "tag-verified", reads: "Yes", writes: "Yes: add and remove music, switch and remove watch faces.", note: "Tested on a real watch."},
  warning: {tier: "Works, with a warning", tierClass: "tag-experimental", reads: "Yes", writes: "Yes, after you accept a one-time warning.", note: "Expected to behave like the MagicWatch 2; pending verification on this model."},
  readOnly: {tier: "Read-only", tierClass: "", reads: "Yes", writes: "No. HuaBridge won't change anything on this watch.", note: "Not every kind of data may be available on every model."},
};

const devices = {
  fit4: { name: "Huawei Watch Fit 4", ...tiers.full },
  fit3: { name: "Huawei Watch Fit 3", ...tiers.warning, note: "Expected to behave like the Watch Fit 4; pending verification on this model." },
  fit4pro: { name: "Huawei Watch Fit 4 Pro", ...tiers.warning, note: "Expected to behave like the Watch Fit 4; pending verification on this model." },
  fit5: { name: "Huawei Watch Fit 5", ...tiers.warning, note: "Expected to behave like the Watch Fit 4; pending verification on this model." },
  fit5pro: { name: "Huawei Watch Fit 5 Pro", ...tiers.warning, note: "Expected to behave like the Watch Fit 4; pending verification on this model." },
  magic2: { name: "Honor MagicWatch 2", ...tiers.full },
  gt2: { name: "Huawei Watch GT 2 / GT 2 Pro", ...tiers.warning },
  other: { name: "Another Huawei watch", ...tiers.readOnly },
};

const select = document.querySelector("#device-select");
if (select) {
  const tier = document.querySelector("#support-tier");
  const name = document.querySelector("#support-name");
  const reads = document.querySelector("#support-reads");
  const writes = document.querySelector("#support-writes");
  const note = document.querySelector("#support-note");

  const render = (key) => {
    const device = devices[key];
    if (!device) return;
    tier.textContent = device.tier;
    tier.className = "tag " + device.tierClass;
    name.textContent = device.name;
    reads.textContent = device.reads;
    writes.textContent = device.writes;
    note.textContent = device.note;
  };

  select.addEventListener("change", () => render(select.value));
}

// Download buttons default to macOS; a Linux browser gets the Linux label. Same releases page.
const platform = (navigator.userAgentData && navigator.userAgentData.platform) || navigator.platform || "";
if (/linux/i.test(platform + " " + navigator.userAgent) && !/android/i.test(navigator.userAgent)) {
  for (const link of document.querySelectorAll("a.button[data-download]")) {
    if (link.textContent.includes("macOS")) link.textContent = "Download for Linux";
  }
}

// The mobile menu is a <details>; close it once a link is chosen.
const menu = document.querySelector(".nav-menu");
if (menu) {
  menu.addEventListener("click", (event) => {
    if (event.target.closest("a")) menu.open = false;
  });
  document.addEventListener("keydown", (event) => {
    if (event.key === "Escape" && menu.open) {
      menu.open = false;
      menu.querySelector("summary").focus();
    }
  });
}

// Copy button for the build commands: copies only the commands, without comments or prompts.
const copyButton = document.querySelector(".copy-button");
if (copyButton && navigator.clipboard) {
  copyButton.hidden = false;
  copyButton.addEventListener("click", async () => {
    const lines = Array.from(copyButton.parentElement.querySelectorAll(".cmd"), (line) => line.textContent);
    try {
      await navigator.clipboard.writeText(lines.join("\n") + "\n");
      copyButton.textContent = "Copied";
    } catch {
      copyButton.textContent = "Copy failed";
    }
    copyButton.addEventListener("blur", () => (copyButton.textContent = "Copy"), { once: true });
  });
}

// Reveal on scroll. Content is visible by default: only items wholly below the viewport are
// hidden, and only when motion is allowed and IntersectionObserver exists, so anchor jumps,
// headless screenshots and failed observers never leave a section blank.
const motionOk = window.matchMedia("(prefers-reduced-motion: no-preference)").matches;
if (motionOk && "IntersectionObserver" in window) {
  const below = (item) => item.getBoundingClientRect().top > window.innerHeight;
  const show = (item) => {
    item.classList.add("reveal-run");
    item.classList.remove("reveal-pending");
  };
  const pending = Array.from(document.querySelectorAll("[data-reveal]")).filter(below);
  const groups = new Map();

  const observer = new IntersectionObserver(
    (entries) => {
      for (const entry of entries) {
        if (!entry.isIntersecting && below(entry.target)) continue;
        show(entry.target);
        observer.unobserve(entry.target);
      }
    },
    { rootMargin: "0px 0px -6% 0px", threshold: 0.04 },
  );

  for (const item of pending) {
    const group = item.closest("section") || document.body;
    const index = groups.get(group) || 0;
    groups.set(group, index + 1);
    item.style.setProperty("--reveal-delay", `${Math.min(index * 70, 280)}ms`);
    item.classList.add("reveal-pending");
    observer.observe(item);
  }

  // An anchor jump can land past items the observer has not reported yet.
  const revealPassed = () => {
    for (const item of pending) if (!below(item)) show(item);
  };
  window.addEventListener("hashchange", revealPassed);
  window.addEventListener("scroll", revealPassed, { passive: true });
}
