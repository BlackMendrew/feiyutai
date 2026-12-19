#!/usr/bin/env python3
"""
Feiyutai Local Demo Intranet Server (Zero Dependencies, Python 3.8+ stdlib)

Listens on http://127.0.0.1:18765 and provides:
  - GET  /                         Overview & test links
  - GET  /oa/expense-form          Chinese OA Expense Reimbursement form (for browser fill/click/read)
  - POST /api/oa/submit            Accepts OA form submissions and issues receipt numbers
  - GET  /api/submissions          Lists submitted OA forms in memory
  - GET  /api/tickets/<id>         Token-protected ticket lookup (supports ?echo=1 for secret scrubbing test)
  - GET  /api/expenses?month=...   Token-protected expense items for Excel export
  - GET  /health                   Health check
"""

import argparse
import datetime as dt
import json
import re
import threading
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from urllib.parse import parse_qs, unquote, urlparse

HOST = "127.0.0.1"
PORT = 18765
DEMO_TOKEN = "demo-intranet-token-2026"

LOCK = threading.Lock()
SUBMISSIONS = []

MOCK_TICKETS = {
    "TKT-1001": {
        "ticketId": "TKT-1001",
        "title": "财务部报销审批流卡在部门主管节点",
        "customer": "华东大区 · 财务共享中心",
        "priority": "P1 - 紧急",
        "status": "处理中（已定位权限配置差异）",
        "assignee": "李明（企业应用组）",
        "slaDeadline": "2026-12-19 18:00",
    },
    "TKT-1002": {
        "ticketId": "TKT-1002",
        "title": "新入职员工企业微信单点登录提示 403",
        "customer": "研发中心 · 基础架构部",
        "priority": "P2 - 高",
        "status": "待客户确认（已同步组织架构）",
        "assignee": "王芳（IAM 团队）",
        "slaDeadline": "2026-12-20 12:00",
    },
    "TKT-2026": {
        "ticketId": "TKT-2026",
        "title": "飞鱼台内网工具插件 Chrome MV3 联调工单",
        "customer": "效率工程团队",
        "priority": "P1 - 紧急",
        "status": "已解决（已下发签名白名单）",
        "assignee": "陈晨（桌面平台组）",
        "slaDeadline": "2026-12-19 20:00",
    },
}

MOCK_EXPENSES = [
    {"orderNo": "BX-202612-001", "applicant": "张伟", "department": "财务部", "amount": 1280.50, "status": "APPROVED", "month": "2026-12"},
    {"orderNo": "BX-202612-002", "applicant": "李敏", "department": "研发部", "amount": 560.00, "status": "APPROVED", "month": "2026-12"},
    {"orderNo": "BX-202612-003", "applicant": "王强", "department": "市场部", "amount": 3420.80, "status": "PENDING", "month": "2026-12"},
    {"orderNo": "BX-202612-004", "applicant": "赵敏", "department": "运营部", "amount": 890.00, "status": "APPROVED", "month": "2026-12"},
    {"orderNo": "BX-202611-001", "applicant": "陈晨", "department": "效率工程", "amount": 420.00, "status": "APPROVED", "month": "2026-11"},
]

OA_EXPENSE_HTML = """<!DOCTYPE html>
<html lang="zh-CN">
<head>
  <meta charset="UTF-8" />
  <meta name="viewport" content="width=device-width, initial-scale=1.0" />
  <title>内网 OA · 费用报销申请单</title>
  <style>
    :root { --bg: #f4f6f9; --card: #ffffff; --border: #dce1e8; --primary: #2563eb; --text: #1e293b; --muted: #64748b; }
    * { box-sizing: border-box; }
    body { margin: 0; padding: 32px 16px; font-family: -apple-system, BlinkMacSystemFont, "Segoe UI", "Microsoft YaHei", sans-serif; background: var(--bg); color: var(--text); }
    .container { max-width: 680px; margin: 0 auto; }
    .header { display: flex; justify-content: space-between; align-items: center; margin-bottom: 20px; }
    .header h1 { margin: 0; font-size: 22px; }
    .badge { background: #dbeafe; color: #1d4ed8; padding: 4px 10px; border-radius: 999px; font-size: 12px; font-weight: 600; }
    .card { background: var(--card); border: 1px solid var(--border); border-radius: 12px; padding: 24px; box-shadow: 0 2px 10px rgba(15, 23, 42, 0.05); }
    .field { margin-bottom: 16px; }
    .field label { display: block; font-size: 14px; font-weight: 600; margin-bottom: 6px; }
    .field input { width: 100%; padding: 10px 12px; border: 1px solid #cbd5e1; border-radius: 8px; font-size: 14px; }
    .field input:focus { outline: none; border-color: var(--primary); box-shadow: 0 0 0 3px rgba(37, 99, 235, 0.12); }
    .actions { display: flex; gap: 12px; margin-top: 20px; }
    button { border: 0; border-radius: 8px; padding: 10px 18px; font-size: 14px; font-weight: 600; cursor: pointer; }
    #submit-btn { background: var(--primary); color: #fff; }
    #reset-btn { background: #e2e8f0; color: #334155; }
    .receipt { display: none; margin-top: 20px; padding: 16px; border-radius: 10px; background: #ecfdf5; border: 1px solid #6ee7b7; color: #065f46; }
    .receipt.visible { display: block; }
    .receipt-code { font-family: ui-monospace, SFMono-Regular, Menlo, Consolas, monospace; font-size: 18px; font-weight: 700; margin-top: 6px; }
    .hint { color: var(--muted); font-size: 12px; margin-top: 12px; }
  </style>
</head>
<body>
  <div class="container">
    <div class="header">
      <h1>费用报销申请单</h1>
      <span class="badge">模拟内网 OA · 127.0.0.1:18765</span>
    </div>
    <div class="card">
      <form id="oa-expense-form">
        <div class="field">
          <label for="invoice-code">发票代码</label>
          <input id="invoice-code" name="invoiceCode" type="text" placeholder="10-12 位数字发票代码" />
        </div>
        <div class="field">
          <label for="invoice-number">发票号码</label>
          <input id="invoice-number" name="invoiceNumber" type="text" placeholder="8-20 位发票号码" required />
        </div>
        <div class="field">
          <label for="invoice-date">开票日期</label>
          <input id="invoice-date" name="invoiceDate" type="text" placeholder="YYYY-MM-DD" />
        </div>
        <div class="field">
          <label for="expense-amount">报销金额</label>
          <input id="expense-amount" name="amount" type="text" placeholder="例如 1280.50" required />
        </div>
        <div class="field">
          <!-- Intentionally no <label> so Feiyutai tools can verify target.placeholder matching -->
          <input id="expense-reason" name="reason" type="text" placeholder="请输入费用事由说明" />
        </div>
        <div class="actions">
          <button id="submit-btn" type="button">提交报销单</button>
          <button id="reset-btn" type="button">清空重填</button>
        </div>
      </form>
      <div id="receipt-box" class="receipt" role="status">
        <div>报销单已提交至财务审批流，回执单号：</div>
        <div id="receipt-no" class="receipt-code"></div>
      </div>
      <p class="hint">提示：提交记录可通过 GET /api/submissions 查询校验。</p>
    </div>
  </div>
  <script>
    const submitBtn = document.getElementById('submit-btn');
    const resetBtn = document.getElementById('reset-btn');
    const receiptBox = document.getElementById('receipt-box');
    const receiptNoEl = document.getElementById('receipt-no');

    submitBtn.addEventListener('click', async () => {
      const payload = {
        invoiceCode: document.getElementById('invoice-code').value.trim(),
        invoiceNumber: document.getElementById('invoice-number').value.trim(),
        invoiceDate: document.getElementById('invoice-date').value.trim(),
        amount: document.getElementById('expense-amount').value.trim(),
        reason: document.getElementById('expense-reason').value.trim(),
      };
      if (!payload.invoiceNumber || !payload.amount) {
        alert('请先填写发票号码与报销金额');
        return;
      }
      const res = await fetch('/api/oa/submit', {
        method: 'POST',
        headers: { 'Content-Type': 'application/json' },
        body: JSON.stringify(payload),
      });
      const data = await res.json();
      if (data && data.receiptNo) {
        receiptNoEl.textContent = data.receiptNo;
        receiptBox.classList.add('visible');
      }
    });

    resetBtn.addEventListener('click', () => {
      document.getElementById('oa-expense-form').reset();
      receiptNoEl.textContent = '';
      receiptBox.classList.remove('visible');
    });
  </script>
</body>
</html>
"""

INDEX_HTML = """<!DOCTYPE html>
<html lang="zh-CN">
<head><meta charset="UTF-8" /><title>Feiyutai Demo Intranet</title></head>
<body style="font-family: sans-serif; max-width: 720px; margin: 40px auto; line-height: 1.6;">
  <h1>肥鱼台本地联调模拟内网服务（127.0.0.1:18765）</h1>
  <ul>
    <li><a href="/oa/expense-form">/oa/expense-form</a> —— 模拟 OA 费用报销申请单（用于浏览器语义定位填报体验）</li>
    <li><code>GET /api/submissions</code> —— 查看已提交的 OA 报销单列表</li>
    <li><code>GET /api/tickets/TKT-1001</code> —— 需携带 <code>Authorization: Bearer demo-intranet-token-2026</code></li>
    <li><code>GET /api/expenses?month=2026-12</code> —— 需携带 <code>Authorization: Bearer demo-intranet-token-2026</code></li>
  </ul>
</body>
</html>
"""


class DemoHandler(BaseHTTPRequestHandler):
    server_version = "FeiyutaiDemoIntranet/1.0"

    def log_message(self, fmt, *args):
        ts = dt.datetime.now().strftime("%H:%M:%S")
        print(f"[{ts}] {self.address_string()} - {fmt % args}", flush=True)

    def _send_json(self, status, payload):
        body = json.dumps(payload, ensure_ascii=False, indent=2).encode("utf-8")
        self.send_response(status)
        self.send_header("Content-Type", "application/json; charset=utf-8")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def _send_html(self, status, html):
        body = html.encode("utf-8")
        self.send_response(status)
        self.send_header("Content-Type", "text/html; charset=utf-8")
        self.send_header("Content-Length", str(len(body)))
        self.end_headers()
        self.wfile.write(body)

    def _check_auth(self):
        auth = self.headers.get("Authorization", "").strip()
        if auth != f"Bearer {DEMO_TOKEN}":
            self._send_json(
                401,
                {
                    "error": "Unauthorized",
                    "message": "Missing or invalid Authorization Bearer token",
                    "hint": "Configure secret 'demo_intranet_token' in Feiyutai Vault bound to http://127.0.0.1:18765/*",
                },
            )
            return None
        return auth

    def do_GET(self):
        parsed = urlparse(self.path)
        path = parsed.path
        qs = parse_qs(parsed.query)

        if path == "/" or path == "":
            self._send_html(200, INDEX_HTML)
            return

        if path == "/health":
            self._send_json(200, {"ok": True, "service": "feiyutai-demo-intranet"})
            return

        if path in ("/oa", "/oa/", "/oa/expense-form"):
            self._send_html(200, OA_EXPENSE_HTML)
            return

        if path == "/api/submissions":
            with LOCK:
                items = list(SUBMISSIONS)
            self._send_json(200, {"count": len(items), "items": items})
            return

        if path.startswith("/api/tickets/"):
            auth = self._check_auth()
            if auth is None:
                return
            raw_id = unquote(path[len("/api/tickets/") :]).strip().upper()
            if not raw_id:
                self._send_json(400, {"error": "Missing ticket ID"})
                return

            ticket = MOCK_TICKETS.get(raw_id)
            if not ticket:
                if re.match(r"^TKT-\d+$", raw_id):
                    ticket = {
                        "ticketId": raw_id,
                        "title": f"模拟内网工单 {raw_id}：系统权限与审批流咨询",
                        "customer": "内部测试事业部",
                        "priority": "P2 - 普通",
                        "status": "处理中",
                        "assignee": "值班工程师",
                        "slaDeadline": dt.date.today().strftime("%Y-%m-%d") + " 18:00",
                    }
                else:
                    self._send_json(404, {"error": "NOT_FOUND", "ticketId": raw_id})
                    return

            resp = dict(ticket)
            # Support secret scrubbing test when ?echo=1 or X-Debug-Echo: 1 is passed
            if qs.get("echo") == ["1"] or self.headers.get("X-Debug-Echo") == "1":
                resp["debugTokenEcho"] = auth
            self._send_json(200, resp)
            return

        if path == "/api/expenses":
            auth = self._check_auth()
            if auth is None:
                return
            month = (qs.get("month", [""])[0] or "").strip()
            items = [x for x in MOCK_EXPENSES if not month or x["month"] == month]
            self._send_json(200, {"month": month or "ALL", "items": items})
            return

        self._send_json(404, {"error": "Not Found", "path": path})

    def do_POST(self):
        parsed = urlparse(self.path)
        if parsed.path == "/api/oa/submit":
            length = int(self.headers.get("Content-Length", "0") or "0")
            raw = self.rfile.read(length).decode("utf-8", errors="replace") if length > 0 else "{}"
            try:
                data = json.loads(raw)
            except json.JSONDecodeError:
                self._send_json(400, {"error": "Invalid JSON body"})
                return

            with LOCK:
                seq = len(SUBMISSIONS) + 1
                today = dt.date.today().strftime("%Y%m%d")
                receipt_no = f"BX-{today}-{seq:03d}"
                record = {
                    "receiptNo": receipt_no,
                    "invoiceCode": str(data.get("invoiceCode", "")).strip(),
                    "invoiceNumber": str(data.get("invoiceNumber", "")).strip(),
                    "invoiceDate": str(data.get("invoiceDate", "")).strip(),
                    "amount": str(data.get("amount", "")).strip(),
                    "reason": str(data.get("reason", "")).strip(),
                    "submittedAt": dt.datetime.now().isoformat(timespec="seconds"),
                }
                SUBMISSIONS.append(record)
            self._send_json(200, {"ok": True, "receiptNo": receipt_no, "record": record})
            return

        self._send_json(404, {"error": "Not Found", "path": parsed.path})


class ReusableThreadingHTTPServer(ThreadingHTTPServer):
    allow_reuse_address = True


def main():
    parser = argparse.ArgumentParser(description="Feiyutai Local Demo Intranet Server")
    parser.add_argument("--host", default=HOST)
    parser.add_argument("--port", type=int, default=PORT)
    args = parser.parse_args()

    srv = ReusableThreadingHTTPServer((args.host, args.port), DemoHandler)
    print(f"Feiyutai Demo Intranet running at http://{args.host}:{args.port}/", flush=True)
    print(f"  OA Expense Form : http://{args.host}:{args.port}/oa/expense-form", flush=True)
    print(f"  API Bearer Token: {DEMO_TOKEN}", flush=True)
    try:
        srv.serve_forever()
    except KeyboardInterrupt:
        print("\nShutting down demo server...", flush=True)
        srv.shutdown()


if __name__ == "__main__":
    main()
