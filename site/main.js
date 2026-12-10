// Progressive enhancement only: the page reads completely without this file.

const devices = {
  fit4: {
    name: "Huawei Watch Fit 4",
    tier: "Verified",
    tierClass: "tag-verified",
    reads: "Available",
    writes: "Allowed: music upload and delete, watch-face activate and delete.",
    note: "Real-watch traces cover the transport, authentication, capability gates and the Fit 4's quirks.",
  },
  fit3: {
    name: "Huawei Watch Fit 3",
    tier: "Experimental",
    tierClass: "tag-experimental",
    reads: "Available",
    writes: "Needs --experimental-ok in the CLI, or a one-time warning in the desktop app.",
    note: "Experimental: this model inherits the Fit 4's behaviour with no trace of its own.",
  },
  fit4pro: {
    name: "Huawei Watch Fit 4 Pro",
    tier: "Experimental",
    tierClass: "tag-experimental",
    reads: "Available",
    writes: "Needs --experimental-ok in the CLI, or a one-time warning in the desktop app.",
    note: "Experimental: this model inherits the Fit 4's behaviour with no trace of its own.",
  },
  fit5: {
    name: "Huawei Watch Fit 5",
    tier: "Experimental",
    tierClass: "tag-experimental",
    reads: "Available",
    writes: "Needs --experimental-ok in the CLI, or a one-time warning in the desktop app.",
    note: "Experimental: this model inherits the Fit 4's behaviour with no trace of its own.",
  },
  fit5pro: {
    name: "Huawei Watch Fit 5 Pro",
    tier: "Experimental",
    tierClass: "tag-experimental",
    reads: "Available",
    writes: "Needs --experimental-ok in the CLI, or a one-time warning in the desktop app.",
    note: "Experimental: this model inherits the Fit 4's behaviour with no trace of its own.",
  },
  magic2: {
    name: "Honor MagicWatch 2",
    tier: "Unverified",
    tierClass: "",
    reads: "Available",
    writes: "Refused. Pairing and read-only reads stay available.",
    note: "No source states this model's protocol behaviour. A reader it does not support is skipped, not guessed.",
  },
  other: {
    name: "Another registry model",
    tier: "Unverified",
    tierClass: "",
    reads: "Available",
    writes: "Refused. Pairing and read-only reads stay available.",
    note: "The GT and Band families are unverified. Do not expect every reader to apply to every model.",
  },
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
