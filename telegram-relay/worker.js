export default {
  async fetch(request, env) {
    const url = new URL(request.url);
    const path = url.pathname;

    if (request.method === "POST" && path === "/telegram/webhook") {
      return handleTelegramWebhook(request, env);
    }
    if (request.method === "POST" && path === "/pair/start") {
      return handlePairStart(request, env);
    }
    if (request.method === "GET" && path === "/device/poll") {
      return handleDevicePoll(request, env, url);
    }
    if (request.method === "POST" && path === "/device/send") {
      return handleDeviceSend(request, env);
    }
    return new Response("Zenith Telegram Relay OK", { status: 200 });
  },
};

async function handlePairStart(request, env) {
  const { code, device_id, device_secret } = await request.json();
  if (!code || !device_id || !device_secret) {
    return json({ ok: false, error: "missing_fields" }, 400);
  }
  await env.ZENITH_TG_KV.put(
    `pair:${code.toUpperCase()}`,
    JSON.stringify({ device_id, device_secret }),
    { expirationTtl: 600 }
  );
  await env.ZENITH_TG_KV.put(
    `dev:${device_id}`,
    JSON.stringify({ device_secret, last_seen: Date.now() })
  );
  return json({ ok: true });
}

async function handleTelegramWebhook(request, env) {
  const update = await request.json();
  const msg = update.message || update.callback_query?.message;
  const chatId = msg?.chat?.id;
  if (!chatId) return json({ ok: true });

  const text = (update.message?.text || "").trim();
  if (text.startsWith("/start ")) {
    const code = text.slice(7).trim().toUpperCase();
    const pairRaw = await env.ZENITH_TG_KV.get(`pair:${code}`);
    if (pairRaw) {
      const { device_id } = JSON.parse(pairRaw);
      await env.ZENITH_TG_KV.put(`chat:${chatId}`, device_id);
      await env.ZENITH_TG_KV.delete(`pair:${code}`);
      await queueUpdate(env, device_id, update);
      return json({ ok: true });
    }
  }

  const deviceId = await env.ZENITH_TG_KV.get(`chat:${chatId}`);
  if (!deviceId) {
    await tgApi(env, "sendMessage", {
      chat_id: chatId,
      text: "👋 Open Zenith Desktop → Settings → Automations → Telegram and click Link Telegram to get your pairing code.",
    });
    return json({ ok: true });
  }

  const devRaw = await env.ZENITH_TG_KV.get(`dev:${deviceId}`);
  const dev = devRaw ? JSON.parse(devRaw) : null;
  if (!dev || Date.now() - (dev.last_seen || 0) > 60000) {
    await tgApi(env, "sendMessage", {
      chat_id: chatId,
      text: "💤 Your Zenith Desktop is currently offline. Your message was queued.",
    });
  }
  await queueUpdate(env, deviceId, update);
  return json({ ok: true });
}

async function handleDevicePoll(request, env, url) {
  const deviceId = url.searchParams.get("device_id") || "";
  const auth = (request.headers.get("Authorization") || "").replace(/^Bearer\s+/i, "");
  const devRaw = await env.ZENITH_TG_KV.get(`dev:${deviceId}`);
  if (!devRaw) return json({ ok: false, error: "unknown_device" }, 401);
  const dev = JSON.parse(devRaw);
  if (dev.device_secret !== auth) return json({ ok: false, error: "unauthorized" }, 401);

  dev.last_seen = Date.now();
  await env.ZENITH_TG_KV.put(`dev:${deviceId}`, JSON.stringify(dev));

  const qKey = `queue:${deviceId}`;
  const qRaw = await env.ZENITH_TG_KV.get(qKey);
  const updates = qRaw ? JSON.parse(qRaw) : [];
  if (updates.length > 0) {
    await env.ZENITH_TG_KV.delete(qKey);
  }
  return json({ ok: true, updates });
}

async function handleDeviceSend(request, env) {
  const { device_id, method, payload } = await request.json();
  const auth = (request.headers.get("Authorization") || "").replace(/^Bearer\s+/i, "");
  const devRaw = await env.ZENITH_TG_KV.get(`dev:${device_id}`);
  if (!devRaw) return json({ ok: false, error: "unknown_device" }, 401);
  const dev = JSON.parse(devRaw);
  if (dev.device_secret !== auth) return json({ ok: false, error: "unauthorized" }, 401);

  await tgApi(env, method, payload);
  return json({ ok: true });
}

async function queueUpdate(env, deviceId, update) {
  const qKey = `queue:${deviceId}`;
  const existing = await env.ZENITH_TG_KV.get(qKey);
  const arr = existing ? JSON.parse(existing) : [];
  arr.push(update);
  if (arr.length > 50) arr.splice(0, arr.length - 50);
  await env.ZENITH_TG_KV.put(qKey, JSON.stringify(arr), { expirationTtl: 86400 });
}

async function tgApi(env, method, body) {
  await fetch(`https://api.telegram.org/bot${env.TELEGRAM_BOT_TOKEN}/${method}`, {
    method: "POST",
    headers: { "Content-Type": "application/json" },
    body: JSON.stringify(body),
  });
}

function json(data, status = 200) {
  return new Response(JSON.stringify(data), {
    status,
    headers: { "Content-Type": "application/json" },
  });
}
