"use strict";
const $ = (selector) => document.querySelector(selector);
const dialog = $("#dialog");
const model = {
  config: null, network: "", wallet: "", page: "home", dash: null, private: null, operator: null,
  busy: false, csrf: "", lastError: "", pollAt: 0, polling: false,
};
const pages = {
  home: "Home", wallet: "Wallet", verification: "Ant’s Kiss", mining: "Mining",
  network: "Network", settings: "Settings", operator: "Registry operator",
};
const statuses = {
  awaiting_operator: "Awaiting operator", submitted: "Submitted", confirmed: "Confirmed",
  stale: "Expired or discarded", failed: "Failed", reorged: "Reorganized",
};
const kinds = {
  transfer: "Transfer", mine: "Mining request", apply: "Enrollment", move_city: "City update",
  review: "Verification result", recheck: "Re-verification", periodic: "Periodic review",
  suspension: "Suspension review", enrollment: "Enrollment review", accommodation: "Accommodation review",
};
const ZERO = "0".repeat(64);

function element(tag, attributes = {}, ...children) {
  const out = document.createElement(tag);
  for (const [key, value] of Object.entries(attributes)) {
    if (value === null || value === undefined || value === false) continue;
    if (key === "class") out.className = value;
    else if (key.startsWith("on")) out.addEventListener(key.slice(2), value);
    else if (key === "text") out.textContent = value;
    else out.setAttribute(key, value === true ? "" : value);
  }
  for (const child of children.flat(Infinity)) {
    if (child === null || child === undefined || child === false) continue;
    out.append(child instanceof Node ? child : document.createTextNode(String(child)));
  }
  return out;
}
const div = (cls, ...children) => element("div", {class: cls}, ...children);
const row = (...children) => div("row", ...children);
const card = (title, ...children) => div("card", element("h2", {}, title), ...children);
const empty = (message) => div("empty", message);
const muted = (text) => element("p", {class:"muted"}, text);
const code = (text) => element("code", {}, text);
const badge = (label, tone = "") => element("span", {class: `badge ${tone}`}, label);
const statusBadge = (key) => badge(statuses[key] || key, key === "confirmed" ? "good" : (key === "failed" ? "bad" : "warn"));
const button = (text, fn, opts = {}) => element("button", {
  type: "button", class: opts.primary ? "primary" : opts.quiet ? "quiet" : "",
  disabled: opts.disabled || undefined, onclick: fn,
}, text);
const detail = (...entries) => element("dl", {class: "detail"},
  ...entries.flatMap(([key, val]) => [element("dt", {}, key), element("dd", {}, val ?? "Unavailable")]));
const list = (children) => element("ul", {class:"list"}, children.map(item => element("li", {}, item)));
const intro = (title, description, controls) => div("page-heading", div("", element("h1", {}, title), description && muted(description)), controls);
const network = () => model.config?.networks.find(item => item.id === model.network);
const wallet = () => model.config?.wallets.find(item => item.id === model.wallet);
const chain = () => model.dash?.chain;
const online = () => model.dash?.source === "producer";
const profile = () => online() && model.private?.checkpoint === chain()?.checkpoint ? model.private.data : null;
const recorded = () => model.dash?.activity || [];
const field = (name, label, options = {}) => ({name, label, ...options});
const pw = (label = "Wallet password", name = "password") => field(name, label, {type:"password"});
const options = (wallets) => wallets.map(item => [item.id, item.label]);
const operatorWallets = () => model.config.wallets.filter(item => item.public_key === network()?.operator);
const context = () => ({network: model.network, wallet: model.wallet});

function mry(value) {
  if (value === null || value === undefined) return "—";
  const n = BigInt(value);
  const whole = (n / 10000000n).toLocaleString("en-US");
  const fraction = (n % 10000000n).toString().padStart(7, "0").replace(/0+$/, "");
  return fraction ? `${whole}.${fraction}` : whole;
}
function money(value) { return value == null ? "Unavailable" : `${mry(value)} MRY`; }
function adjustment(packet) {
  if (!packet) return "Private";
  if (packet.standing === "Suspended") return "Suspended";
  if (packet.reward_basis_points == null) return "Ineligible";
  const points = (packet.reward_basis_points - 10000) / 100;
  return `${points > 0 ? "+" : ""}${points}%`;
}
function date(seconds) { return seconds ? new Date(seconds * 1000).toLocaleString() : "—"; }
function short(text) { return text ? `${text.slice(0, 10)}…${text.slice(-6)}` : "—"; }

async function rpc(action, body = {}) {
  const response = await fetch(`/api/${action}`, {
    method: "POST", cache: "no-store", credentials: "same-origin",
    headers: {"Content-Type":"application/json", "X-Mirror-CSRF": model.csrf},
    body: JSON.stringify(body),
  });
  const payload = await response.json();
  if (!response.ok) throw Object.assign(new Error(payload.error || "Mirror could not finish."), {code: payload.code});
  return action === "session" ? payload : payload.result;
}
function toast(message, error = false) {
  const out = $("#toast");
  out.className = error ? "error" : "";
  out.textContent = message;
}
function goto(page) {
  if (model.page === page) { render(); return; }
  location.hash = page;
}
function createSelect(entries, selected, placeholder) {
  const input = element("select");
  if (placeholder !== undefined) input.append(element("option", {value:""}, placeholder));
  for (const [value, title] of entries) input.append(element("option", {value}, title));
  input.value = selected || "";
  return input;
}
function selector(label, entries, value, update) {
  const select = createSelect(entries, value, label);
  select.setAttribute("aria-label", label);
  select.addEventListener("change", () => { update(select.value); refresh(true); });
  return select;
}
function switchNetwork(id) {
  model.network = id;
  model.dash = model.private = model.operator = null;
}
function switchWallet(id) {
  model.wallet = id;
  model.dash = model.private = null;
}
async function config() {
  model.config = await rpc("config");
  if (!network() && model.config.networks.length) switchNetwork(model.config.networks[0].id);
  if (!wallet() && model.config.wallets.length) switchWallet(model.config.wallets[0].id);
}
async function refresh(renderAfter = true) {
  const snapshot = context();
  if (!snapshot.network) { if (renderAfter) render(); return; }
  try {
    const response = await rpc("dashboard", snapshot);
    if (snapshot.network !== model.network || snapshot.wallet !== model.wallet) return;
    model.dash = response;
    if (!online() || model.private?.checkpoint !== chain()?.checkpoint) model.private = null;
    if (!online() || model.operator?.tip !== chain()?.tip) model.operator = null;
    model.lastError = "";
  } catch (error) {
    model.dash = model.private = model.operator = null;
    model.lastError = error.message;
  }
  if (renderAfter) render();
}
function finish(message, refreshConfig = false) {
  return async () => {
    if (refreshConfig) await config();
    await refresh();
    if (message) toast(message);
  };
}
async function quick(action, input, message) {
  if (model.busy) return;
  model.busy = true;
  try {
    await rpc(action, input);
    await finish(message)();
  } catch (error) { toast(error.message, true); }
  finally { model.busy = false; }
}

function form(title, fields, handler, {submit = "Continue", description = "", preview = null} = {}) {
  dialog.replaceChildren();
  const error = div("form-error");
  error.setAttribute("role", "alert");
  const close = button("Close", () => { if (!send.disabled) dialog.close(); }, {quiet:true});
  dialog.append(div("dialog-head", element("h2", {id:"dialog-title"}, title), close));
  const inputs = [];
  const layout = element("form", {class:"form"});
  if (description) layout.append(muted(description));
  if (preview) layout.append(preview);
  for (const spec of fields) {
    let input;
    if (spec.type === "many") {
      const choices = spec.options.map(([id,label]) => {
        const box = element("input", {type:"checkbox", value:id});
        return [box, element("label", {class:"checkbox"}, box, label)];
      });
      layout.append(element("fieldset", {}, element("legend", {}, spec.label), choices.map(([,label]) => label)));
      inputs.push([spec, choices.map(([box]) => box)]);
      continue;
    }
    if (spec.type === "select") input = createSelect(spec.options, spec.value ?? "", "Choose…");
    else if (spec.type === "textarea") input = element("textarea", {rows:4});
    else input = element("input", {type:spec.type || "text", accept:spec.type === "file" ? ".json,application/json" : null});
    input.name = spec.name;
    input.required = spec.required ?? !["file","checkbox"].includes(spec.type);
    input.autocomplete = spec.type === "password" ? "off" : "off";
    if (spec.type !== "file" && spec.type !== "select") input.value = spec.value ?? "";
    if (spec.type === "checkbox") input.checked = Boolean(spec.value);
    if (spec.placeholder) input.placeholder = spec.placeholder;
    if (spec.inputmode) input.inputMode = spec.inputmode;
    layout.append(element("label", {class:spec.type === "checkbox" ? "checkbox" : "field"},
      spec.type === "checkbox" ? [input, element("span", {}, spec.label)] : [element("span", {}, spec.label), input],
      spec.hint && element("small", {class:"fieldsmall"}, spec.hint)));
    inputs.push([spec,input]);
  }
  const send = element("button", {type:"submit", class:"primary"}, submit);
  layout.append(error, row(send));
  layout.addEventListener("submit", async (event) => {
    event.preventDefault();
    if (send.disabled) return;
    model.busy = true;
    send.disabled = close.disabled = true;
    send.textContent = "Working…";
    error.textContent = "";
    const fields = {};
    try {
      for (const [spec,input] of inputs) {
        if (spec.type === "many") fields[spec.name] = input.filter(box => box.checked).map(box => box.value);
        else if (spec.type === "file") {
          const file = input.files[0];
          if (file?.size > 900000) throw new Error("Choose a JSON file under 900 KB.");
          fields[spec.name] = file ? JSON.parse(await file.text()) : null;
        } else {
          fields[spec.name] = spec.type === "checkbox" ? input.checked : input.value;
          if (spec.type === "password") input.value = "";
        }
      }
      await handler(fields);
    } catch (failure) { error.textContent = failure instanceof SyntaxError ? "The selected JSON could not be read." : failure.message; }
    finally {
      model.busy = false;
      send.disabled = close.disabled = false;
      send.textContent = submit;
    }
  });
  dialog.append(layout);
  if (!dialog.open) dialog.showModal();
}
dialog.addEventListener("cancel", (event) => { if (model.busy) event.preventDefault(); });
dialog.addEventListener("close", () => dialog.replaceChildren());

function walletDialog(action, candidate = "") {
  const create = action === "create";
  const restore = action === "restore";
  const fields = [field("label", "Wallet name", {required: create || restore})];
  if (!create) fields.push(field("path", restore ? "Encrypted backup path" : "Existing wallet path", {value:candidate, placeholder:"~/mirror-networks/personal-test/wallets/example.wallet"}));
  fields.push(field(restore ? "destination" : "path", create || restore ? "New wallet path (optional)" : "Wallet path", {
    required:false, hint:"Defaults to the GUI wallet folder."
  }));
  if (!create && !restore) fields.pop();
  fields.push(pw());
  form(create ? "Create encrypted wallet" : restore ? "Restore encrypted wallet" : "Open existing wallet", fields, async (data) => {
    const selected = await rpc(`wallet-${action}`, data);
    await config();
    switchWallet(selected.id);
    dialog.close();
    await refresh();
    toast(restore ? "Encrypted wallet restored." : "Wallet selected.");
  }, {submit:create ? "Create wallet" : restore ? "Restore wallet" : "Open wallet"});
}
function unlockWallet() {
  if (!wallet()) return walletDialog("open");
  form("Unlock local activity", [pw()], async (data) => {
    await rpc("wallet-unlock", {...data, wallet:model.wallet});
    dialog.close();
    await finish("Wallet unlocked for this session.")();
  }, {submit:"Unlock"});
}
function backupWallet() {
  form("Back up encrypted wallet", [field("destination","New backup path (optional)",{required:false,hint:"Defaults to the configured backup folder."}),pw()], async (data) => {
    const result = await rpc("wallet-backup",{...data,wallet:model.wallet});
    form("Wallet backup verified", [], () => dialog.close(), {preview: detail(["Encrypted copy",code(result.path)]),submit:"Done"});
  }, {submit:"Back up wallet"});
}
async function copyAddress() {
  try { await navigator.clipboard.writeText(wallet().address); toast("Wallet address copied."); }
  catch { toast("Select and copy the address from the Receive panel.", true); }
}
function receive() {
  if (!wallet()) return goto("wallet");
  form("Receive MRY", [], () => dialog.close(), {
    submit:"Done", description:"Share this address with the sender on the same experimental network.",
    preview: div("stack", code(wallet().address), row(button("Copy address", copyAddress))),
  });
}
function sendTransfer() {
  if (!wallet() || !online()) return goto(network() ? "wallet" : "network");
  form("Send MRY", [field("recipient","Recipient address"),field("amount","Amount in MRY",{inputmode:"decimal",placeholder:"0.00"})], async (data) => {
    const transfer = await rpc("wallet-review", {...context(), ...data});
    form("Review transfer", [pw()], async (confirm) => {
      await rpc("wallet-send", {token:transfer.token, password:confirm.password});
      dialog.close();
      await finish("Transfer signed. Open Operator to authorize the pending transfer.")();
    }, {submit:"Sign transfer", description:"The operator authorizes this transfer before it enters a block.",
      preview:detail(["Amount",money(transfer.nusa)],["Amount in Nusa",transfer.nusa],["From",code(transfer.from)],["To",code(transfer.recipient)])});
  }, {submit:"Review transfer"});
}
function localActivity(entries = recorded()) {
  if (!wallet()) return empty("Select a wallet to see its local activity.");
  if (!model.dash?.wallet_unlocked) return div("",empty("Unlock the selected wallet to see its local activity."),row(button("Unlock wallet", unlockWallet)));
  if (!entries.length) return empty("This wallet has no locally tracked activity yet.");
  return list(entries.slice().reverse().slice(0, 14).map(item => div("spread",
    div("",element("strong",{},kinds[item.kind] || item.kind),
      div("muted mini",item.nusa ? `${money(item.nusa)} · ${short(item.recipient)}` : date(item.time),
        item.status === "confirmed" && item.height !== undefined ? ` · block ${item.height}` : "")),
    row(statusBadge(item.status), item.status === "awaiting_operator" &&
      button("Discard", () => confirmDiscard(item), {quiet:true})))));
}
function confirmDiscard(item) {
  form("Discard pending request", [], async () => {
    await rpc("discard",{network:model.network,id:item.id});
    dialog.close();
    await finish("Request discarded from the local queue.")();
  }, {description:"Discard the local request before operator authorization. Any previously shared copy remains valid until it expires.",submit:"Discard request"});
}
function privateInbox() {
  if (!wallet()) return goto("wallet");
  form("Open private inbox", [pw()], async (data) => {
    model.private = await rpc("inbox",{...context(),...data});
    dialog.close();
    render();
    toast("Private registry refreshed.");
  }, {submit:"Open inbox",description:"Unlock the selected wallet to retrieve its signed private registry view."});
}
function privateAction(action, assignment) {
  const labels = {apply:"Apply for registration", move_city:"Update city", recheck:"Request re-verification",
    review:"Submit verification result", mine:"Request mining"};
  let fields = [];
  if (action === "apply" || action === "move_city") fields.push(field("city","City code",{hint:"Lowercase letters, digits and hyphens."}));
  if (action === "apply") fields.push(field("accommodation","Capture accommodation",{type:"select",required:false,
    options:[["designated_finger_unavailable","Designated finger unavailable"],["standard_ecg_unavailable","Standard ECG unavailable"],["other_capture_limitation","Other capture limitation"]]}));
  if (action === "review") {
    fields.push(field("answer","Result",{type:"select",options:[["supports","Supports"],["contradicts","Contradicts"],["inconclusive","Inconclusive"]]}));
    if (assignment.can_attach_capture) fields.push(field("capture","Standardized capture JSON",{type:"file",hint:"Use the signed observation’s supervised V1 fingerprint and ECG export."}));
  }
  fields.push(pw());
  form(labels[action], fields, async (data) => {
    await rpc("participant",{...context(),...data,action,assignment:assignment?.assignment});
    dialog.close();
    await finish(action === "mine" ? "Mining request signed for the current block parent. It awaits operator authorization." : "Signed request is awaiting operator processing.")();
  }, {submit:"Sign request", description:action === "mine" ? "The pinned registry operator must authorize a block. A mining request expires when the parent changes." : assignment?.claim});
}

function home() {
  const c = chain();
  const p = profile();
  const active = p?.assignments.filter(item => item.active).length;
  const view = model.dash;
  const source = view?.source === "stopped" ? "Stopped node snapshot" : view?.source === "peer" ? "Follower observation" : online() ? "Live producer" : "Disconnected";
  return [intro("Home",network() ? `${network().name} · Experimental test currency` : "Select an experimental network."),
    div("hero",div("rings",element("i"),element("i"),element("i")),
      div("hero-main",div("hero-label",wallet() ? `${wallet().label} · Confirmed balance` : "Confirmed balance"),
        div("balance",mry(c?.account?.nusa),element("span",{},"MRY")),div("hero-label",source),
        row(button("Send",sendTransfer,{primary:true,disabled:!online() || !wallet()}),
            button("Receive",receive,{disabled:!wallet()}),!network() && button("Open network",openNetwork))),
      div("hero-side",detail(["Identity",p?.status || "Private"],["Verifier standing",p?.standing || "Private"],
        ["Reputation",p?.points ?? "Private"],["Reward adjustment",adjustment(p)],["Pending assignments",active ?? "Private"]))),
    div("stats",
      stat("Verified humans",c?.humans),stat("Block height",c?.height),
      stat("Total issued",c ? money(c.issued) : null),stat("Remaining ordinary",c ? money(c.remaining) : null)),
    div("grid",card("Recent activity",localActivity()),
      card("Network status",detail(["Observation",source],["Reachable nodes",view?.nodes.filter(item => item.online).length],
        ["Supply allowance",c ? money(c.allowance) : null],["Bootstrap grants",c?.grants],["Tip",c?.tip ? code(c.tip) : null],
        ["Observed",view ? date(view.observed) : null]),
      row(button("Network controls",() => goto("network")),button("Open private inbox",privateInbox,{disabled:!online() || !wallet()}))))];
}
function stat(label, value) { return element("dl",{class:"stat"},element("dt",{},label),element("dd",{},value ?? "—")); }
function walletPage() {
  return [intro("Wallet","Encrypted local wallets and confirmed MRY.",row(
    button("Create wallet",() => walletDialog("create"),{primary:true}),button("Open wallet",() => walletDialog("open")))),
    div("grid",div("stack",
      card(wallet()?.label || "Selected wallet",wallet() ? detail(["Address",code(wallet().address)],
        ["Confirmed balance",money(chain()?.account?.nusa)],["Nusa",chain()?.account?.nusa],["Source",model.dash?.source || "Disconnected"]) : empty("Create or open an encrypted wallet."),
        row(button("Send MRY",sendTransfer,{primary:true,disabled:!online() || !wallet()}),button("Receive MRY",receive,{disabled:!wallet()}),
          button("Copy address",copyAddress,{disabled:!wallet()}))),
      card("Local transfers",localActivity(recorded().filter(item => item.kind === "transfer")))),
      div("stack",card("Recovery",muted("Encrypted wallet backups retain the original password."),
        row(button("Back up wallet",backupWallet,{disabled:!wallet()}),button("Restore wallet",() => walletDialog("restore")))),
      network()?.wallet_candidates.length ? card("Wallet files found in this network",
        list(network().wallet_candidates.map(path => div("spread",code(path),button("Open",() => walletDialog("open",path)))))) : null))];
}
function verificationPage() {
  const p = profile();
  const enabled = online() && Boolean(wallet());
  return [intro("Ant’s Kiss","Private identity and human-supervised verification.",button("Open private inbox",privateInbox,{primary:true,disabled:!enabled})),
    div("grid",div("stack",
      card("My identity",p ? detail(["Status",p.status],["Current city",p.city],["Standing",p.standing],
        ["Reputation points",p.points],["Reward adjustment",adjustment(p)],["Next periodic review",p.next_periodic_at ? date(p.next_periodic_at) : "—"],
        ["Suspension",p.standing === "Suspended" ? `Until ${date(p.suspended_until)}` : p.suspension_review_pending ? "Uniqueness review pending" : "None"],
        ["Registry observation",date(p.observed_at)]) : empty("Open the private inbox with your wallet password."),
        row(button("Apply for registration",() => privateAction("apply"),{disabled:!enabled}),
          button("Update city",() => privateAction("move_city"),{disabled:!enabled}),button("Request re-verification",() => privateAction("recheck"),{disabled:!enabled}))),
      card("Pending verification and history",p?.cases.length ? list(p.cases.map(item => div("spread",
        div("",element("strong",{},kinds[item.purpose] || item.purpose),
          div("muted mini",item.reason.replaceAll("_"," ") + ` · ${item.submitted} received`)),badge(item.outcome || "Pending")))) :
        empty(p ? "There are no subject cases in this inbox." : "Private case history is locked."))),
      card("My assignments",p?.assignments.length ? list(p.assignments.slice().reverse().map(item => div("stack",
        div("spread",element("strong",{},kinds[item.purpose] || item.purpose),badge(item.active ? "Pending" : item.your_answer || "Closed",item.active?"warn":"")),
        item.active && muted(item.instructions), item.active && row(button("Submit result",() => privateAction("review",item),{primary:true}))))) :
        empty(p ? "There are no assigned reviews." : "Open the inbox to load live assignments.")))];
}
function miningPage() {
  const c = chain(), p = profile();
  return [intro("Mining","One proof-of-work attempt per authorized block."),
    div("stats",stat("Base reward",c ? money(c.base_reward) : null),stat("Adjustment",adjustment(p)),
      stat("Remaining ordinary",c ? money(c.remaining) : null),stat("Last reward",c?.latest_reward ? money(c.latest_reward.nusa) : null)),
    div("grid",card("Participant request",detail(["Eligibility at registry checkpoint",p ? p.mining_eligible ? "Eligible" : "Ineligible" : "Open private inbox"],
      ["Verifier standing",p?.standing],["Latest proof time",model.dash?.work_us ? `${model.dash.work_us} µs` : "No local proof observed"]),
      row(button("Sign mining request",() => privateAction("mine"),{primary:true,disabled:!online() || !wallet()}),
        button("Open private inbox",privateInbox,{disabled:!online() || !wallet()}))),
      card("My mining requests",localActivity(recorded().filter(item => item.kind === "mine"))))];
}
function openNetwork() {
  form("Open an existing network",[
    field("root","Network folder",{value:model.config.suggested_network}),
    field("bundle","Public bundle folder (optional)",{required:false,hint:"Use this when the folder containing manifest.mnm2 and genesis.mrb2 is nested."}),
    field("name","Display name (optional)",{required:false}),
  ], async (data) => {
    const preview = await rpc("network-preview",data);
    form("Confirm trusted network pins", [
      field("registry","Private registry folder (optional)",{required:false,value:preview.registry}),
    ], async (options) => {
      const linked = await rpc("network-open",{...data,...options,...preview,registry:options.registry,name:data.name});
      await config();
      switchNetwork(linked.id);
      dialog.close();
      await finish("Existing network opened.")();
    }, {submit:"Open network",description:"Confirm these pins against your trusted local network records.",preview:detail([
      "Configuration",code(preview.config)],["Genesis",code(preview.genesis)],["Node folders found",preview.nodes.length])});
  }, {submit:"Review network"});
}
function createNetwork() {
  if (model.config.wallets.length < 3) {
    form("Prepare bootstrap wallets",[],() => {dialog.close();goto("wallet");},{
      description:"Create or open three separate wallets first. The registry operator holds one wallet and the two bootstrap humans hold the others.",submit:"Go to Wallet"});
    return;
  }
  const choices = options(model.config.wallets);
  form("Create experimental network",[
    field("name","Network name"),field("root","New network folder (optional)",{required:false,hint:"Defaults to ~/mirror-networks/<network name>."}),
    field("port","Producer port",{value:"7441",inputmode:"numeric"}),
    field("operator","Operator wallet",{type:"select",options:choices}),
    field("seed1","First bootstrap wallet",{type:"select",options:choices}),pw("First bootstrap password","seed1Password"),
    field("seed2","Second bootstrap wallet",{type:"select",options:choices}),pw("Second bootstrap password","seed2Password"),
    field("city","City code",{value:"local-city"}),
    field("synthetic","Use disposable synthetic captures",{type:"checkbox",value:false}),
    field("captures","Supervised bootstrap JSON (optional for synthetic)",{type:"file"}),
  ],async (data) => {
    const created = await rpc("network-create",data);
    await config();
    switchNetwork(created.id);
    dialog.close();
    await finish("Fresh network initialized. Start the producer to use it.")();
  },{submit:"Generate genesis",description:"Choose two independently supervised humans for the experimental network. Synthetic captures are for a separate disposable network."});
}
function nodeDialog(node) {
  const existing = Boolean(node);
  const settings = [
    field("port","Local listen port",{value:node?.port || (7441 + network().nodes.length),inputmode:"numeric"}),
    field("peers","Known peers (optional)",{type:"textarea",required:false,value:node?.peers.join("\n") ??
      (network().nodes.length ? `127.0.0.1:${network().nodes[0].port}` : ""),hint:"One numeric IP address and port per line."}),
  ];
  if (!existing) settings.unshift(field("label","Node name"),field("path","Existing node folder (optional)",{
    required:false,hint:"Leave blank to initialize a new folder inside this network."}));
  form(existing ? "Configure node" : "Add local node",settings,async (data) => {
    await rpc(existing ? "node-configure" : "node-add",{...data,network:model.network,node:node?.id,peers:data.peers.split("\n").map(line=>line.trim()).filter(Boolean)});
    dialog.close();
    await finish("Node configuration saved.",true)();
  },{submit:existing ? "Save configuration" : "Add node"});
}
async function nodeLog(node) {
  try {
    const lines = await rpc("node-log",{network:model.network,node:node.id});
    form("Sanitized node log",[],() => dialog.close(),{
      preview:lines.length ? element("pre",{class:"log"},lines.join("\n")) : empty("There is no GUI-managed log for this node."),submit:"Done",
    });
  } catch (error) { toast(error.message,true); }
}
function networkPage() {
  const net = network();
  return [intro("Network","Local node configuration and verified chain status.",
    row(button("Open existing network",openNetwork),button("Create network",createNetwork,{primary:true}))),
    net ? div("grid",card("Local nodes",net.nodes.length ? list(net.nodes.map((node,index) => {
      const live = model.dash?.nodes.find(item => item.id === node.id);
      const sync = live?.online && chain() ? (live.tip === chain().tip ? "In sync" : "Different tip") : null;
      const owned = live?.owned;
      return div("stack",div("spread",element("strong",{},node.label, index === 0 ? " · Producer" : ""),
        row(badge(live?.state || "Unknown",live?.online?"good":""),sync && badge(sync))),
        detail(["Endpoint",code(`127.0.0.1:${node.port}`)],["Height",live?.height],["Tip",live?.tip ? code(live.tip) : null],
          ["Peers",node.peers.length ? node.peers.join(", ") : "None"]),
        row(button("Start node",() => quick("node-start",{network:model.network,node:node.id},"Node started."),{disabled:owned || live?.online}),
          button("Stop node",() => quick("node-stop",{network:model.network,node:node.id},"Node stopped cleanly."),{disabled:!owned}),
          button("Configure",() => nodeDialog(node),{disabled:owned}),button("Logs",() => nodeLog(node))));
    })) : empty("Initialize a local node to serve or synchronize this network."),row(button("Add local node",() => nodeDialog(),{primary:true}))),
    card("Pinned network",detail(["Network mode",net.mode === "synthetic" ? "Disposable synthetic" : "Experimental"],
      ["Folder",code(net.root)],["Configuration pin",code(net.config)],["Genesis pin",code(net.genesis)],
      ["Total issued",money(chain()?.issued)],["Maximum permitted",money(chain()?.allowance)],
      ["Verified humans",chain()?.humans]))) :
    empty("Open the founder’s existing network folder or create a separate disposable one.")];
}
function selectOperatorFields() {
  return [field("operator","Pinned operator wallet",{type:"select",options:options(operatorWallets()),value:operatorWallets()[0]?.id}),
    pw("Operator wallet password")];
}
function operatorUnlock() {
  if (!operatorWallets().length) return walletDialog("open");
  form("Open operator queue",selectOperatorFields(),async (data) => {
    model.operator = await rpc("operator-overview",{network:model.network,...data});
    dialog.close();
    render();
  },{submit:"Open operator queue",description:"The selected wallet must match the operator key pinned by the network."});
}
function authorize(mode) {
  if (!operatorWallets().length) return walletDialog("open");
  const queue = model.operator?.queue || [];
  const privateKinds = ["apply","move_city","review","recheck"];
  const mining = queue.filter(item => item.kind === "mine").map(item=>[item.id,`${item.wallet_label} · ${date(item.time)}`]);
  const items = queue.filter(item => (mode === "apply" ? privateKinds : ["transfer"]).includes(item.kind))
    .map(item=>[item.id,`${item.wallet_label} · ${kinds[item.kind]} ${item.nusa ? money(item.nusa) : ""}`]);
  const fields = selectOperatorFields();
  if (mode === "initialize") fields.push(field("period","Periodic review interval in days",{value:"180",inputmode:"numeric"}),
    field("captures","Bootstrap capture JSON (optional for new GUI networks)",{type:"file"}));
  else if (mode === "bootstrap") fields.push(field("seedIndex","Bootstrap payout wallet",{type:"select",
    options:network().seeds.map((seed,index)=>[String(index),short(seed.address)]),value:"0"}));
  else fields.push(field("miner","Signed mining request",{type:"select",options:mining,value:mining[0]?.[0]}));
  if (items.length && mode !== "initialize") fields.push(field("items",mode === "apply" ? "Signed registry requests" : "Signed transfers",{type:"many",options:items}));
  const title = {initialize:"Initialize private registry",authorize:"Authorize block",apply:"Process registry requests",bootstrap:"Authorize bootstrap block"}[mode];
  form(title,fields,async (data) => {
    if (mode === "bootstrap") data.seedIndex = Number(data.seedIndex);
    await rpc("operator-authorize",{network:model.network,mode,...data});
    model.operator = null;
    dialog.close();
    await finish("Authorized batch submitted to the producer. Refresh to verify inclusion.")();
  },{submit:"Authorize and submit",description:mode === "apply" ? "An empty request list schedules due verification. The selected miner signs separately." :
    mode === "initialize" ? "Use the supervised seed captures from this experimental network." : "The pinned operator authorizes the pending batch for the current block parent."});
}
function operatorPage() {
  const o = model.operator;
  const ready = Boolean(o && online());
  const started = chain()?.checkpoint && chain().checkpoint !== ZERO;
  const hasMine = Boolean(o?.queue.some(item => item.kind === "mine"));
  return [intro("Registry operator","Private administration for the network’s pinned operator.",button("Open operator queue",operatorUnlock,{primary:true,disabled:!online()})),
    div("grid",div("stack",card("Block authorization",
      muted("Participant requests and the operator’s block authorization use separate wallets."),
      row(button("Initialize private registry",() => authorize("initialize"),{disabled:!online() || Boolean(started)}),
        !started && button("Authorize bootstrap block",() => authorize("bootstrap"),{disabled:!ready}),
        started && button("Authorize block",() => authorize("authorize"),{primary:true,disabled:!ready || !hasMine}),
        started && button("Process registry requests",() => authorize("apply"),{disabled:!ready || !hasMine}))),
      card("Protected pending queue",o?.queue.length ? list(o.queue.map(item => div("spread",
        div("",element("strong",{},item.wallet_label),div("muted mini",kinds[item.kind] || item.kind)),statusBadge(item.status)))) :
        empty(o ? "There are no signed requests awaiting authorization." : "Authenticate with the pinned operator wallet to view the queue."))),
      card("Recent authorized batches",o?.batches.length ? list(o.batches.slice().reverse().map(item => div("spread",
        div("",element("strong",{},({initialize:"Registry activation",authorize:"Authorized block",apply:"Registry update",bootstrap:"Bootstrap block"})[item.kind]),
          div("muted mini",item.height !== undefined ? `Block ${item.height}` : date(item.time))),statusBadge(item.status)))) :
        empty(o ? "There are no authorization records." : "Unlock the operator queue to view submission status.")),
      card("Private registry backup",muted("A full-network archive includes the protected registry. Authorize the backup with the pinned operator wallet."),
        row(button("Manage backups",() => goto("settings"),{disabled:!network()}))),
      card("Pending registry cases",o?.cases.length ? list(o.cases.map(item => div("spread",
        div("",element("strong",{},kinds[item.purpose] || item.purpose),
          div("muted mini",`${item.outstanding} outstanding · ${short(item.case)}`)),
        badge(item.unresolved ? "Unresolved" : item.insufficient ? "Insufficient reviewers" : "Awaiting review","warn")))) :
        empty(o ? "There are no pending cases." : "Private registry cases are locked.")))];
}
function archiveDialog(restore) {
  const fields = restore ? [field("archive","Backup archive",{type:"select",options:model.config.archives.map(item=>[item,item])}),
    field("destination","New network folder"),field("operator","Archive operator wallet",{type:"select",options:options(model.config.wallets),value:operatorWallets()[0]?.id}),pw("Operator wallet password")]
    : [field("name","Backup name",{value:`${network().name} backup`}),...selectOperatorFields()];
  form(restore ? "Restore network into a new folder" : "Back up full network",fields,async (data) => {
    const result = await rpc(restore?"network-restore":"network-backup",{...data,network:model.network});
    await config();
    await refresh();
    form(restore ? "Network archive restored" : "Archive checksum verified",[],() => dialog.close(), {
      submit:"Done",preview:detail(["Location",code(result.path)],["SHA-256",code(result.sha256)]),
      description:restore ? "Open the restored folder in Network to confirm its pins before starting a node." : "The archive is private plaintext. Keep it on protected storage.",
    });
  },{submit:restore?"Verify and restore": "Stop nodes and back up",
    description:restore?"Restore checks the SHA-256 sidecar and each archive entry. Use a new Linux folder.":"GUI-managed nodes stop cleanly. External writers must be stopped before the archive can be verified."});
}
function registryLink() {
  form("Link existing private registry",[field("path","Registry folder",{value:network().registry}),...selectOperatorFields()],async (data)=>{
    await rpc("registry-link",{...data,network:model.network});
    model.private = model.operator = null;
    dialog.close();
    await finish("Registry location saved.",true)();
  },{submit:"Save registry location"});
}
function shutdown() {
  form("Shut down Mirror",[],async () => {
    await rpc("shutdown");
    dialog.close();
    model.config = model.dash = model.private = model.operator = null;
    model.lastError = "Mirror stopped. Reopen it from the launcher.";
    render();
  },{submit:"Stop nodes and exit",description:"Mirror will stop the nodes started by this graphical application."});
}
function theme(value) {
  document.documentElement.dataset.theme = value;
  try { localStorage.setItem("mirror-theme",value); } catch {}
}
function settingsPage() {
  const net = network();
  const released = model.config.version;
  return [intro("Settings","Local appearance, data locations and backup."),
    div("grid",div("stack",
      card("Appearance",row(button("Dark theme",()=>theme("dark")),button("Light theme",()=>theme("light")))),
      card("Backup management",muted("Full archives contain private plaintext registry files. Encrypted wallet backups are managed in Wallet."),
        row(button("Back up network",()=>archiveDialog(false),{primary:true,disabled:!net}),
            button("Restore network",()=>archiveDialog(true),{disabled:!model.config.archives.length}))),
      card("Session",row(button("Lock private views", async () => {
        try {
          await rpc("lock-views");
          model.private = model.operator = null;
          await finish("Private views locked.")();
        } catch (error) { toast(error.message, true); }
      }),button("Shut down Mirror",shutdown)))),
    div("stack",card("Local locations",detail(...Object.entries(model.config.locations).map(([key,value])=>[key,code(value)]),
      ["Selected network",net?.root ? code(net.root) : null],["Registry",net?.registry ? code(net.registry) : null],["Version",released]),
      row(button("Link registry",registryLink,{disabled:!net}),button("Network configuration",()=>goto("network")))),
      card("Documentation",row(
        element("a",{class:"button",href:"/guide",target:"_blank",rel:"noopener"}, "User guide"),
        element("a",{class:"button",href:"/security",target:"_blank",rel:"noopener"}, "Privacy and security")))))];
}
function render() {
  const container = $("#content");
  for (const item of document.querySelectorAll("[data-page]"))
    item.dataset.page === model.page ? item.setAttribute("aria-current","page") : item.removeAttribute("aria-current");
  if (!model.config) {
    $("#controls").replaceChildren();
    container.replaceChildren(intro("Mirror"),empty(model.lastError || "Opening your local workspace…"));
    return;
  }
  $("#controls").replaceChildren(selector("Selected network",model.config.networks.map(item=>[item.id,item.name]),model.network,switchNetwork),
    selector("Selected wallet",options(model.config.wallets),model.wallet,switchWallet),
    button("Refresh",async()=>{await refresh();toast(model.lastError || "Workspace refreshed.",Boolean(model.lastError));}));
  const views = {home,wallet:walletPage,verification:verificationPage,mining:miningPage,network:networkPage,settings:settingsPage,operator:operatorPage};
  const focused = container.contains(document.activeElement) && document.activeElement.matches("button")
    ? document.activeElement.textContent : null;
  container.replaceChildren(...views[model.page]());
  if (focused) {
    const replacements = Array.from(container.querySelectorAll("button")).filter(b => b.textContent === focused && !b.disabled);
    if (replacements.length === 1) replacements[0].focus({preventScroll:true});
  }
}
window.addEventListener("hashchange",() => {
  const page = location.hash.slice(1);
  if (Object.hasOwn(pages,page)) {
    model.page = page;
    render();
    window.scrollTo(0,0);
    $("#content").focus({preventScroll:true});
  }
});
async function boot() {
  try {
    const choice = localStorage.getItem("mirror-theme");
    if (choice === "light" || choice === "dark") theme(choice);
    else if (matchMedia("(prefers-color-scheme: light)").matches) theme("light");
  } catch {}
  try {
    const value = location.hash.slice(1);
    const token = new URLSearchParams(value).get("open");
    if (token) history.replaceState(null,"","/");
    else if (Object.hasOwn(pages,value)) model.page = value;
    model.csrf = (await rpc("session",{token})).csrf;
    await config();
    await refresh();
  } catch (error) { model.lastError = error.message; render(); }
}
setInterval(async () => {
  const active = document.activeElement;
  if (!model.config || !model.network || model.busy || model.polling || dialog.open || active?.matches("input,select,textarea")
      || document.visibilityState === "hidden") return;
  if (Date.now() - model.pollAt < 6000) return;
  model.pollAt = Date.now();
  model.polling = true;
  try { await refresh(); }
  finally { model.polling = false; }
}, 1500);
boot();
