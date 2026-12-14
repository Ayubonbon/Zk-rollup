// ---------- State (lives in memory, a refresh clears it) ----------
let bids = [];     // buy orders waiting. Best (highest price) first.
let asks = [];     // sell orders waiting. Best (lowest price) first.
let trades = [];   // completed trades
let nextId = 1;
let busy = false;  // true while an order is animating through the pipeline
let lastFp = "";

// ---------- Grab elements ----------
const $ = (id) => document.getElementById(id);
const form = $("order-form");
const messageEl = $("message");
const steps = document.querySelectorAll("#pipeline li");
const sleep = (ms) => new Promise((r) => setTimeout(r, ms));

// ---------- Helpers ----------
function showMessage(text, cls) {
  messageEl.className = cls || "";
  messageEl.textContent = text;
}

// Fill a table body from rows (arrays of text). Uses textContent, so it is safe.
function fillTable(tbody, rows, cols) {
  tbody.innerHTML = "";
  if (rows.length === 0) {
    const tr = document.createElement("tr");
    const td = document.createElement("td");
    td.colSpan = cols;
    td.className = "empty";
    td.textContent = "Nothing here yet.";
    tr.appendChild(td);
    tbody.appendChild(tr);
    return;
  }
  rows.forEach((cells) => {
    const tr = document.createElement("tr");
    cells.forEach((c) => {
      const td = document.createElement("td");
      td.textContent = c;
      tr.appendChild(td);
    });
    tbody.appendChild(tr);
  });
}

function render() {
  const bookRow = (o) => ["#" + o.id, o.trader, o.qty, o.price];
  fillTable($("bids-body"), bids.map(bookRow), 4);
  fillTable($("asks-body"), asks.map(bookRow), 4);
  fillTable($("trades-body"), trades.map((t) => [t.id, t.buyer, t.seller, t.qty, t.price, t.time]), 6);
}

// SHA-256 of the whole book = the "state fingerprint"
async function fingerprint() {
  const text = JSON.stringify([bids, asks]);
  try {
    const buf = await crypto.subtle.digest("SHA-256", new TextEncoder().encode(text));
    return [...new Uint8Array(buf)].map((b) => b.toString(16).padStart(2, "0")).join("");
  } catch (e) {
    let h = 5381; // simple fallback if crypto.subtle is unavailable
    for (const ch of text) h = ((h * 33) ^ ch.charCodeAt(0)) >>> 0;
    return h.toString(16).padStart(8, "0").repeat(8);
  }
}

async function updateFingerprint() {
  const fp = await fingerprint();
  $("prev-fp").textContent = lastFp ? lastFp.slice(0, 32) + "..." : "-";
  $("fp").textContent = fp.slice(0, 32) + "...";
  lastFp = fp;
}

// ---------- The matching engine ----------
// Takes a new order, returns the list of trades it caused. Leftover quantity rests in the book.
function matchOrder(order) {
  const made = [];
  const book = order.side === "BUY" ? asks : bids; // the opposite side
  while (order.qty > 0 && book.length > 0) {
    const best = book[0];
    const priceOk = order.side === "BUY" ? best.price <= order.price : best.price >= order.price;
    if (!priceOk) break;

    const qty = Math.min(order.qty, best.qty);
    const isBuy = order.side === "BUY";
    made.push({
      id: trades.length + made.length + 1,
      buyer: isBuy ? order.trader : best.trader,
      seller: isBuy ? best.trader : order.trader,
      qty: qty,
      price: best.price, // trade happens at the waiting order's price
      time: new Date().toLocaleTimeString(),
    });
    order.qty -= qty;
    best.qty -= qty;
    if (best.qty === 0) book.shift();
  }

  if (order.qty > 0) {
    const own = order.side === "BUY" ? bids : asks;
    own.push(order);
    own.sort((a, b) =>
      order.side === "BUY" ? b.price - a.price || a.id - b.id : a.price - b.price || a.id - b.id
    );
  }
  return made;
}

// ---------- Pipeline animation ----------
function resetPipeline() {
  steps.forEach((s) => (s.className = ""));
}
async function runStep(i, text) {
  steps.forEach((s, n) => (s.className = n < i ? "done" : n === i ? "active" : ""));
  showMessage(text);
  await sleep(700);
  steps[i].className = "done";
}

// ---------- Place an order ----------
form.addEventListener("submit", async function (event) {
  event.preventDefault();
  if (busy) return;

  const trader = $("trader").value.trim() || "You";
  const side = $("side").value;
  const price = parseInt($("price").value, 10);
  const qty = parseInt($("qty").value, 10);

  if (isNaN(price) || isNaN(qty) || price <= 0 || qty <= 0) {
    showMessage("Please enter a whole-number price and quantity above 0.", "err");
    return;
  }

  busy = true;
  $("place-btn").disabled = true;
  resetPipeline();

  const order = { id: nextId++, trader, side, price, qty };
  const startQty = qty;
  const sideWord = side === "BUY" ? "sell" : "buy";
  const waiting = side === "BUY" ? asks : bids;

  await runStep(0, `Order #${order.id} created: ${side} ${qty} at ${price}.`);
  await runStep(1, "Validated: price and quantity are positive numbers.");
  await runStep(2, waiting.length
    ? `Looking through ${waiting.length} waiting ${sideWord} order(s) for a price that works...`
    : `No ${sideWord} orders are waiting, so there is nothing to match against.`);

  const made = matchOrder(order);
  trades.push(...made);
  render();

  const filled = startQty - order.qty;
  let result;
  if (made.length === 0) {
    result = "No match. The order waits in the book for a counterparty.";
  } else if (order.qty === 0) {
    result = `Fully matched: ${filled} filled across ${made.length} trade(s).`;
  } else {
    result = `Partly matched: ${filled} filled, ${order.qty} left waiting in the book.`;
  }
  await runStep(3, result);

  await updateFingerprint();
  await runStep(4, "State fingerprint updated. Any change to the book changes this hash.");
  showMessage(result, "ok");

  form.reset();
  $("place-btn").disabled = false;
  busy = false;
});

// ---------- Example book and reset ----------
$("example-btn").addEventListener("click", async function () {
  if (busy) return;
  bids = []; asks = []; trades = []; nextId = 1; lastFp = "";
  const seed = [
    ["Asha", "SELL", 100, 3], ["Ravi", "SELL", 101, 5], ["Meera", "SELL", 102, 4],
    ["Kabir", "BUY", 99, 4], ["Zoya", "BUY", 98, 6],
  ];
  seed.forEach(([trader, side, price, qty]) => matchOrder({ id: nextId++, trader, side, price, qty }));
  render();
  await updateFingerprint();
  resetPipeline();
  showMessage("Example book loaded. Try: BUY 5 at 101. It should match 3 at 100 and 2 at 101.");
});

$("reset-btn").addEventListener("click", function () {
  if (busy) return;
  bids = []; asks = []; trades = []; nextId = 1; lastFp = "";
  render();
  $("prev-fp").textContent = "-";
  $("fp").textContent = "-";
  resetPipeline();
  showMessage("");
});

render();
