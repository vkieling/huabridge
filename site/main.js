// Progressive enhancement only: the page reads completely without this file.

const devices = {
  fit4: {
    name: "HUAWEI WATCH FIT 4",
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
    note: "Gadgetbridge ships this model as experimental. It inherits the Fit 4's behaviour with no trace of its own.",
  },
  fit4pro: {
    name: "Huawei Watch Fit 4 Pro",
    tier: "Experimental",
    tierClass: "tag-experimental",
    reads: "Available",
    writes: "Needs --experimental-ok in the CLI, or a one-time warning in the desktop app.",
    note: "Gadgetbridge ships this model as experimental. It inherits the Fit 4's behaviour with no trace of its own.",
  },
  fit5: {
    name: "Huawei Watch Fit 5",
    tier: "Experimental",
    tierClass: "tag-experimental",
    reads: "Available",
    writes: "Needs --experimental-ok in the CLI, or a one-time warning in the desktop app.",
    note: "Gadgetbridge ships this model as experimental. It inherits the Fit 4's behaviour with no trace of its own.",
  },
  fit5pro: {
    name: "Huawei Watch Fit 5 Pro",
    tier: "Experimental",
    tierClass: "tag-experimental",
    reads: "Available",
    writes: "Needs --experimental-ok in the CLI, or a one-time warning in the desktop app.",
    note: "Gadgetbridge ships this model as experimental. It inherits the Fit 4's behaviour with no trace of its own.",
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

if ("IntersectionObserver" in window) {
  document.documentElement.classList.add("js");

  const items = Array.from(document.querySelectorAll("[data-reveal]"));
  const groups = new Map();

  for (const item of items) {
    const group = item.closest("section") || document.body;
    const index = groups.get(group) || 0;
    groups.set(group, index + 1);
    item.style.setProperty("--reveal-delay", `${Math.min(index * 70, 280)}ms`);
  }

  const observer = new IntersectionObserver(
    (entries) => {
      for (const entry of entries) {
        if (!entry.isIntersecting) continue;
        entry.target.classList.add("is-in");
        observer.unobserve(entry.target);
      }
    },
    { rootMargin: "0px 0px -6% 0px", threshold: 0.04 },
  );

  for (const item of items) observer.observe(item);

  // A reader who never scrolls, or a screenshot that stops short, still gets the whole page.
  window.setTimeout(() => {
    for (const item of items) item.classList.add("is-in");
  }, 3200);
}
