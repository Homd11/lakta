// A fake backend for design work in a plain browser. Every screenshot here is
// drawn on a canvas from made-up content: no real files, people or brands.
//
// URL options: ?lang=ar  ?theme=dark  ?q=invoice  ?status=idle|reading|paused
//              ?win10=1  ?noocr=1  ?error=1  ?empty=1  ?first=1
//              ?fail=missing|busy (result actions fail that way)

const SANS = "Segoe UI";
const MONO = "Cascadia Mono, Consolas";

/** A drawing surface that remembers every word it writes and where. */
function surface(width, height) {
  const canvas = new OffscreenCanvas(width, height);
  const ctx = canvas.getContext("2d");
  const words = [];
  const lines = [];

  const setFont = ({ size = 16, weight = 400, font = SANS }) => {
    ctx.font = `${weight} ${size}px ${font.includes(",") ? font : `"${font}"`}`;
  };

  const g = {
    width,
    height,
    fill(color) {
      ctx.fillStyle = color;
      ctx.fillRect(0, 0, width, height);
    },
    rect(x, y, w, h, color, radius = 0) {
      ctx.fillStyle = color;
      ctx.beginPath();
      ctx.roundRect(x, y, w, h, radius);
      ctx.fill();
    },
    stroke(x, y, w, h, color, radius = 0) {
      ctx.strokeStyle = color;
      ctx.lineWidth = 1;
      ctx.beginPath();
      ctx.roundRect(x + 0.5, y + 0.5, w - 1, h - 1, radius);
      ctx.stroke();
    },
    circle(x, y, r, color) {
      ctx.fillStyle = color;
      ctx.beginPath();
      ctx.arc(x, y, r, 0, Math.PI * 2);
      ctx.fill();
    },
    poly(points, color) {
      ctx.fillStyle = color;
      ctx.beginPath();
      points.forEach(([x, y], i) => (i ? ctx.lineTo(x, y) : ctx.moveTo(x, y)));
      ctx.fill();
    },
    gradient(stops, x0 = 0, y0 = 0, x1 = 0, y1 = height) {
      const gradient = ctx.createLinearGradient(x0, y0, x1, y1);
      stops.forEach(([at, color]) => gradient.addColorStop(at, color));
      ctx.fillStyle = gradient;
      ctx.fillRect(0, 0, width, height);
    },
    measure(text, options = {}) {
      setFont(options);
      return ctx.measureText(text).width;
    },
    /**
     * Writes one line word by word, recording each word's box. `x` is the
     * line's start: its left edge, its right edge when `rtl`, or its centre
     * when `center`.
     */
    text(text, x, y, options = {}) {
      const { size = 16, color = "#000", rtl = false, center = false } = options;
      setFont(options);
      ctx.fillStyle = color;
      ctx.textBaseline = "top";
      ctx.direction = "ltr";
      ctx.textAlign = "left";
      const space = ctx.measureText(" ").width;
      const total = ctx.measureText(text).width;
      let at = center ? x - total / 2 : x;
      if (center && rtl) at = x + total / 2;
      for (const word of text.split(" ")) {
        if (!word) {
          at += rtl ? -space : space;
          continue;
        }
        const w = ctx.measureText(word).width;
        const left = rtl ? at - w : at;
        ctx.direction = rtl ? "rtl" : "ltr";
        ctx.textAlign = rtl ? "right" : "left";
        ctx.fillText(word, at, y);
        words.push({ text: word, x: left, y: y + size * 0.12, w, h: size * 1.0 });
        at += rtl ? -(w + space) : w + space;
      }
      lines.push(text);
      return total;
    },
  };
  return { canvas, words, lines, g };
}

// ---- The made-up screenshots ----

const SHOTS = [
  {
    key: "game",
    tags: ["Ace", "Clutch"],
    app: "Arena",
    title: "Arena",
    minutesAgo: 12,
    folder: "C:\\Users\\you\\Videos\\Captures",
    name: (d) => `Arena ${d.date} ${d.time.replaceAll(":", "-")}.png`,
    width: 2560,
    height: 1440,
    draw(g) {
      g.gradient([[0, "#41597A"], [0.55, "#26344A"], [1, "#151C26"]]);
      g.poly([[0, 900], [700, 760], [1300, 820], [2560, 700], [2560, 1440], [0, 1440]], "#2E3A2F");
      g.poly([[300, 1440], [1100, 860], [1460, 860], [2260, 1440]], "#3B4637");
      g.rect(420, 640, 360, 300, "#5D4F3C");
      g.rect(1820, 600, 420, 360, "#4E4434");
      g.rect(1880, 660, 120, 120, "#3A3227");
      g.rect(1180, 30, 200, 76, "rgba(10,14,20,0.75)", 8);
      g.text("13", 1210, 42, { size: 48, weight: 700, color: "#7FE3C4" });
      g.text("9", 1320, 42, { size: 48, weight: 700, color: "#FF7A7A" });
      g.text("ROUND WON", 1280, 420, { size: 84, weight: 700, color: "#FFFFFF", center: true });
      g.text("MATCH POINT", 1280, 530, { size: 32, weight: 600, color: "#FFD166", center: true });
      g.rect(1940, 140, 580, 150, "rgba(10,14,20,0.55)", 6);
      g.text("Nova eliminated Rook", 1960, 156, { size: 26, color: "#E8ECF1" });
      g.text("You eliminated Ash", 1960, 200, { size: 26, color: "#E8ECF1" });
      g.text("ACE", 1960, 240, { size: 30, weight: 700, color: "#FFD166" });
      g.rect(1272, 718, 16, 4, "#FFFFFF");
      g.rect(1278, 712, 4, 16, "#FFFFFF");
      g.text("100", 80, 1300, { size: 64, weight: 700, color: "#FFFFFF" });
      g.text("HP", 220, 1326, { size: 26, weight: 600, color: "#C9D1DB" });
      g.text("25 / 75", 2220, 1300, { size: 64, weight: 700, color: "#FFFFFF" });
    },
  },
  {
    key: "chat-en",
    app: "Squad Chat",
    title: "general - Squad Chat",
    minutesAgo: 40,
    width: 1920,
    height: 1080,
    draw(g) {
      g.fill("#313338");
      g.rect(0, 0, 72, 1080, "#1E1F22");
      for (let i = 0; i < 6; i += 1) g.circle(36, 40 + i * 64, 24, i === 1 ? "#5865F2" : "#3A3C42");
      g.rect(72, 0, 240, 1080, "#2B2D31");
      g.text("Squad", 92, 18, { size: 18, weight: 600, color: "#F2F3F5" });
      ["general", "clips", "squad-night", "help"].forEach((name, i) => {
        if (i === 0) g.rect(82, 64 + i * 40, 220, 34, "#404249", 4);
        g.text(`# ${name}`, 96, 70 + i * 40, { size: 17, color: i === 0 ? "#F2F3F5" : "#949BA4" });
      });
      g.rect(312, 0, 1608, 54, "#313338");
      g.text("# general", 336, 16, { size: 18, weight: 600, color: "#F2F3F5" });
      g.rect(312, 54, 1608, 1, "#26282C");
      const messages = [
        ["Rami", "#F0B232", "gg that ace was clean"],
        ["Lina", "#23A55A", "anyone have the invoice template from last month?"],
        ["Omar", "#5865F2", "check the pinned messages"],
        ["Lina", "#23A55A", "found it, thanks"],
        ["Rami", "#F0B232", "squad night at 9?"],
      ];
      messages.forEach(([who, color, text], i) => {
        const y = 560 + i * 86;
        g.circle(356, y + 22, 20, color);
        g.text(who, 392, y, { size: 17, weight: 600, color });
        g.text(text, 392, y + 26, { size: 17, color: "#DBDEE1" });
      });
      g.rect(332, 1000, 1568, 52, "#383A40", 8);
      g.text("Message #general", 352, 1014, { size: 17, color: "#80848E" });
    },
  },
  {
    key: "button",
    app: "Browser",
    title: "Billing - Browser",
    minutesAgo: 75,
    width: 260,
    height: 84,
    draw(g) {
      g.fill("#FFFFFF");
      g.rect(16, 16, 228, 52, "#2D6CDF", 6);
      g.text("Download invoice", 130, 30, { size: 18, weight: 600, color: "#FFFFFF", center: true });
    },
  },
  {
    key: "chat-ar",
    app: "Messages",
    title: "مكتب المحاسبة",
    minutesAgo: 130,
    width: 1920,
    height: 1080,
    draw(g) {
      g.fill("#E7EBEE");
      g.rect(1480, 0, 440, 1080, "#FFFFFF");
      g.rect(1480, 0, 440, 64, "#F4F5F6");
      g.text("المحادثات", 1890, 18, { size: 22, weight: 600, color: "#1F2328", rtl: true });
      const chats = [
        ["فريق التصميم", "الصور في المرفقات"],
        ["مكتب المحاسبة", "هل وصلتك الفاتورة؟"],
        ["سارة", "تمام، نتكلم بكرة"],
        ["يوسف", "تم إرسال الإيصال"],
        ["العائلة", "مين جاي الجمعة؟"],
      ];
      chats.forEach(([name, last], i) => {
        const y = 84 + i * 84;
        if (i === 1) g.rect(1480, y - 10, 440, 84, "#EEF1F3");
        g.circle(1862, y + 30, 26, ["#9AA5B1", "#7C9A8E", "#B69A8A", "#8E9AB8", "#A89A7C"][i]);
        g.text(name, 1820, y + 4, { size: 19, weight: 600, color: "#1F2328", rtl: true });
        g.text(last, 1820, y + 34, { size: 17, color: "#667085", rtl: true });
      });
      g.rect(0, 0, 1480, 64, "#F4F5F6");
      g.text("مكتب المحاسبة", 1440, 18, { size: 21, weight: 600, color: "#1F2328", rtl: true });
      const bubbles = [
        [false, "صباح الخير، هل وصلتك الفاتورة؟"],
        [true, "نعم وصلت أمس على البريد"],
        [false, "المبلغ 1250 جنيه ويستحق يوم الخميس"],
        [true, "تمام، سأحول المبلغ اليوم"],
        [false, "شكرا، أرسل لي الإيصال بعد التحويل"],
      ];
      bubbles.forEach(([mine, text], i) => {
        const y = 120 + i * 86;
        const w = g.measure(text, { size: 20 }) + 40;
        const right = mine ? 60 + w : 1420;
        g.rect(right - w, y, w, 54, mine ? "#D9FDD3" : "#FFFFFF", 10);
        g.text(text, right - 20, y + 13, { size: 20, color: "#1F2328", rtl: true });
      });
      g.rect(0, 1010, 1480, 70, "#F4F5F6");
      g.rect(40, 1022, 1400, 46, "#FFFFFF", 22);
      g.text("اكتب رسالة", 1410, 1033, { size: 18, color: "#8A94A3", rtl: true });
    },
  },
  {
    key: "order",
    app: "Browser",
    title: "Order confirmed - Market Lane - Browser",
    minutesAgo: 200,
    width: 1440,
    height: 900,
    draw(g) {
      g.fill("#FFFFFF");
      g.rect(0, 0, 1440, 84, "#DEE1E6");
      g.rect(12, 8, 260, 34, "#FFFFFF", 8);
      g.text("Order confirmed", 30, 16, { size: 14, color: "#202124" });
      g.rect(90, 48, 1100, 28, "#F1F3F4", 14);
      g.text("shop.example/orders/48213", 110, 53, { size: 14, color: "#5F6368" });
      g.text("Market Lane", 160, 108, { size: 20, weight: 700, color: "#1D2B36" });
      g.rect(0, 150, 1440, 1, "#E6E8EB");
      g.text("Thanks, your order is confirmed", 160, 190, { size: 34, weight: 600, color: "#1D2B36" });
      g.text("Order number 48213", 160, 244, { size: 18, color: "#5C6670" });
      g.stroke(160, 300, 700, 200, "#DADDE1", 8);
      g.text("Arrives Thursday, 4 December", 190, 324, { size: 20, weight: 600, color: "#1D2B36" });
      g.rect(190, 372, 72, 72, "#E9EDF1", 6);
      g.text("Wireless keyboard", 284, 380, { size: 17, color: "#1D2B36" });
      g.text("1 item", 284, 408, { size: 15, color: "#5C6670" });
      g.text("EGP 1,450", 720, 380, { size: 17, weight: 600, color: "#1D2B36" });
      g.text("Your invoice will be emailed to you.", 160, 540, { size: 16, color: "#5C6670" });
      g.rect(160, 590, 200, 48, "#1D2B36", 6);
      g.text("Track package", 260, 603, { size: 17, weight: 600, color: "#FFFFFF", center: true });
    },
  },
  {
    key: "code",
    app: "Code Editor",
    title: "invoice.rs - billing - Code Editor",
    minutesAgo: 60 * 26,
    width: 1920,
    height: 1080,
    draw(g) {
      g.fill("#1F2329");
      g.rect(0, 0, 56, 1080, "#181B20");
      g.rect(56, 0, 264, 1080, "#1B1E23");
      g.text("EXPLORER", 76, 14, { size: 13, color: "#8B93A1" });
      ["billing", "  invoice.rs", "  mailer.rs", "  order.rs", "main.rs"].forEach((file, i) => {
        if (i === 1) g.rect(56, 44 + i * 28, 264, 28, "#2A2F37");
        g.text(file, 80, 50 + i * 28, { size: 15, color: "#C5CCD6" });
      });
      g.rect(320, 0, 1600, 40, "#1B1E23");
      g.rect(320, 0, 160, 40, "#1F2329");
      g.text("invoice.rs", 340, 10, { size: 15, color: "#E6EAF0" });
      const code = [
        "use crate::billing::Invoice;",
        "use crate::mailer;",
        "",
        "/// Sends the invoice for an order to the customer.",
        "pub fn send_invoice(order: &Order) -> Result<Invoice> {",
        "    let invoice = Invoice::from(order);",
        "    mailer::send(&order.email, &invoice.pdf())?;",
        "    Ok(invoice)",
        "}",
      ];
      code.forEach((line, i) => {
        const y = 64 + i * 30;
        g.text(String(i + 1).padStart(2, " "), 340, y, { size: 17, font: MONO, color: "#5C6370" });
        if (line) {
          const color = line.startsWith("///") ? "#7F8C98" : line.startsWith("use") || line.startsWith("pub") ? "#C792EA" : "#D6DEEB";
          g.text(line, 400, y, { size: 17, font: MONO, color });
        }
      });
      g.rect(0, 1054, 1920, 26, "#323844");
      g.text("Ln 6, Col 18", 1640, 1058, { size: 14, color: "#C5CCD6" });
      g.text("Rust", 1820, 1058, { size: 14, color: "#C5CCD6" });
    },
  },
  {
    key: "sheet",
    app: "Spreadsheets",
    title: "Invoices November.xlsx - Spreadsheets",
    minutesAgo: 60 * 28,
    width: 1920,
    height: 1080,
    draw(g) {
      g.fill("#FFFFFF");
      g.rect(0, 0, 1920, 118, "#F3F4F6");
      ["File", "Home", "Insert", "Formulas", "Data", "View"].forEach((tab, i) =>
        g.text(tab, 24 + i * 96, 14, { size: 15, color: i === 1 ? "#1F6E43" : "#3C4043", weight: i === 1 ? 600 : 400 }),
      );
      g.rect(0, 118, 1920, 34, "#FFFFFF");
      g.text("fx", 80, 126, { size: 15, color: "#5F6368" });
      g.text("=SUM(D2:D6)", 120, 126, { size: 15, color: "#202124" });
      g.rect(0, 152, 1920, 28, "#EEF0F2");
      const cols = [60, 220, 260, 180, 160, 160];
      let x = 60;
      ["A", "B", "C", "D", "E"].forEach((letter, i) => {
        g.text(letter, x + cols[i + 1] / 2 - 5, 157, { size: 14, color: "#5F6368" });
        x += cols[i + 1];
      });
      const rows = [
        ["Invoice", "Client", "Date", "Amount", "Status"],
        ["INV-1041", "Nile Studio", "03/11/2026", "4,500", "Paid"],
        ["INV-1042", "Delta Prints", "07/11/2026", "2,150", "Paid"],
        ["INV-1043", "Sinai Tours", "12/11/2026", "9,800", "Due"],
        ["INV-1044", "Blue Kiosk", "18/11/2026", "1,200", "Paid"],
        ["INV-1045", "Nile Studio", "24/11/2026", "3,300", "Due"],
        ["", "", "Total", "20,950", ""],
      ];
      rows.forEach((cells, r) => {
        const y = 180 + r * 32;
        g.rect(0, y, 60, 32, "#EEF0F2");
        g.text(String(r + 1), 24, y + 7, { size: 14, color: "#5F6368" });
        let cx = 60;
        cells.forEach((cell, c) => {
          if (cell) g.text(cell, cx + 8, y + 7, { size: 15, weight: r === 0 || cell === "Total" ? 600 : 400, color: cell === "Due" ? "#B3261E" : "#202124" });
          cx += cols[c + 1];
        });
        g.rect(0, y + 31, 1920, 1, "#E1E3E6");
      });
      let gx = 60;
      for (const w of cols.slice(1)) {
        g.rect(gx, 152, 1, 900, "#E1E3E6");
        gx += w;
      }
      g.rect(0, 1046, 1920, 34, "#F3F4F6");
      g.rect(70, 1046, 120, 34, "#FFFFFF");
      g.text("November", 92, 1053, { size: 14, weight: 600, color: "#1F6E43" });
      g.text("October", 220, 1053, { size: 14, color: "#5F6368" });
    },
  },
  {
    key: "error",
    app: "Backup",
    title: "Backup",
    minutesAgo: 60 * 30,
    width: 640,
    height: 300,
    draw(g) {
      g.fill("#FFFFFF");
      g.stroke(0, 0, 640, 300, "#C9CDD2");
      g.text("Backup", 16, 10, { size: 14, color: "#3C4043" });
      g.circle(48, 96, 18, "#C42B1C");
      g.text("!", 48, 80, { size: 24, weight: 700, color: "#FFFFFF", center: true });
      g.text("Something went wrong", 84, 76, { size: 20, weight: 600, color: "#1B1B1B" });
      g.text("Error code: 0x80070005", 84, 114, { size: 15, color: "#3C4043" });
      g.text("Access is denied.", 84, 140, { size: 15, color: "#3C4043" });
      g.rect(0, 216, 640, 84, "#F3F3F3");
      g.rect(512, 238, 108, 36, "#FFFFFF", 4);
      g.stroke(512, 238, 108, 36, "#C9CDD2", 4);
      g.text("Close", 566, 246, { size: 15, color: "#1B1B1B", center: true });
    },
  },
  {
    key: "phone",
    minutesAgo: 60 * 33,
    width: 1080,
    height: 2340,
    draw(g) {
      g.fill("#FFFFFF");
      g.text("9:41", 60, 34, { size: 36, weight: 600, color: "#111418" });
      g.rect(940, 44, 70, 30, "#111418", 6);
      g.rect(0, 110, 1080, 150, "#F4F5F7");
      g.circle(110, 185, 46, "#8E9AB8");
      g.text("Study group", 180, 160, { size: 44, weight: 600, color: "#111418" });
      const bubbles = [
        [false, ["Meeting moved to 7 pm"]],
        [true, ["تمام، الرابط في الجروب"], true],
        [false, ["Notes from today's lecture", "are in the drive"]],
        [true, ["شكرا جدا"], true],
        [false, ["Exam is on Sunday,", "chapters 4 to 7"]],
        [true, ["Can someone share the slides?"]],
        [false, ["Sent them in the files tab"]],
      ];
      let y = 320;
      for (const [mine, lines, rtl] of bubbles) {
        const w = Math.max(...lines.map((line) => g.measure(line, { size: 40 }))) + 64;
        const h = lines.length * 54 + 40;
        const left = mine ? 1080 - 50 - w : 50;
        g.rect(left, y, w, h, mine ? "#3D7BF7" : "#EEF0F3", 32);
        lines.forEach((line, i) => {
          const options = { size: 40, color: mine ? "#FFFFFF" : "#111418", rtl };
          g.text(line, rtl ? left + w - 32 : left + 32, y + 20 + i * 54, options);
        });
        y += h + 40;
      }
      g.rect(0, 2190, 1080, 150, "#F4F5F7");
      g.rect(40, 2214, 1000, 90, "#FFFFFF", 45);
      g.text("Message", 90, 2238, { size: 36, color: "#8A94A3" });
    },
  },
  {
    key: "boarding",
    app: "Browser",
    title: "Boarding pass LK 204 - Browser",
    minutesAgo: 60 * 50,
    width: 1200,
    height: 560,
    draw(g) {
      g.fill("#F1F2F5");
      g.rect(40, 40, 1120, 480, "#FFFFFF", 16);
      g.rect(40, 40, 1120, 90, "#16324F", [16, 16, 0, 0]);
      g.text("Boarding pass", 80, 68, { size: 26, weight: 600, color: "#FFFFFF" });
      g.text("LK 204", 1010, 68, { size: 26, weight: 600, color: "#FFFFFF" });
      g.text("Cairo", 80, 168, { size: 22, color: "#5C6670" });
      g.text("CAI", 80, 198, { size: 64, weight: 700, color: "#16324F" });
      g.text("Dubai", 480, 168, { size: 22, color: "#5C6670" });
      g.text("DXB", 480, 198, { size: 64, weight: 700, color: "#16324F" });
      [["Gate", "B12", 80], ["Boarding", "14:35", 330], ["Seat", "23A", 600]].forEach(([label, value, x]) => {
        g.text(label, x, 330, { size: 20, color: "#5C6670" });
        g.text(value, x, 362, { size: 40, weight: 600, color: "#16324F" });
      });
      for (let i = 0; i < 46; i += 1) g.rect(880 + i * 5, 170, i % 3 ? 2 : 3, 220, "#16324F");
    },
  },
  {
    key: "recipe",
    app: "Browser",
    title: "طريقة عمل الكشري المصري - Browser",
    minutesAgo: 60 * 74,
    width: 1366,
    height: 768,
    draw(g) {
      g.fill("#FFFFFF");
      g.rect(0, 0, 1366, 70, "#264D3B");
      g.text("مطبخ البيت", 1330, 18, { size: 26, weight: 700, color: "#FFFFFF", rtl: true });
      g.rect(60, 110, 520, 360, "#D7A46B", 10);
      g.circle(320, 290, 150, "#F3E6D2");
      g.circle(320, 290, 110, "#C9853F");
      g.circle(290, 260, 40, "#A4562B");
      g.circle(360, 320, 34, "#8E4A24");
      g.text("طريقة عمل الكشري المصري", 1306, 110, { size: 40, weight: 700, color: "#1F2A24", rtl: true });
      g.text("وقت التحضير 45 دقيقة", 1306, 170, { size: 20, color: "#5F6B64", rtl: true });
      g.text("المكونات", 1306, 236, { size: 28, weight: 600, color: "#1F2A24", rtl: true });
      ["كوب عدس بني", "كوبان أرز", "كوب مكرونة صغيرة", "بصل مقلي", "صلصة طماطم بالخل والثوم"].forEach((item, i) =>
        g.text(item, 1306, 290 + i * 44, { size: 22, color: "#2C3631", rtl: true }),
      );
    },
  },
  {
    key: "wifi",
    app: "Settings",
    title: "Settings",
    minutesAgo: 60 * 76,
    width: 800,
    height: 480,
    draw(g) {
      g.fill("#F3F3F3");
      g.text("Wi-Fi", 40, 28, { size: 28, weight: 600, color: "#1B1B1B" });
      g.rect(40, 92, 720, 340, "#FFFFFF", 8);
      [["Network name", "Lakta-Test-5G"], ["Security", "WPA3-Personal"], ["Network band", "5 GHz"], ["Channel", "36"]].forEach(([label, value], i) => {
        const y = 112 + i * 78;
        g.text(label, 64, y, { size: 15, color: "#5F6368" });
        g.text(value, 64, y + 24, { size: 18, color: "#1B1B1B" });
        if (i) g.rect(64, y - 12, 672, 1, "#E6E6E6");
      });
      g.circle(660, 126, 6, "#0F7B0F");
      g.text("Connected", 674, 116, { size: 15, color: "#0F7B0F" });
    },
  },
  {
    key: "receipt",
    minutesAgo: 60 * 98,
    width: 900,
    height: 1400,
    draw(g) {
      g.fill("#FFFFFF");
      g.rect(0, 0, 900, 220, "#0E5E4E");
      g.text("إيصال دفع", 850, 80, { size: 46, weight: 700, color: "#FFFFFF", rtl: true });
      g.circle(450, 320, 54, "#DDF3EC");
      g.text("تم الدفع بنجاح", 450, 404, { size: 34, weight: 600, color: "#0E5E4E", rtl: true, center: true });
      const rows = [
        ["المبلغ", "450 جنيه"],
        ["رقم العملية", "556201"],
        ["التاريخ", "26/11/2026"],
        ["الخدمة", "فاتورة الكهرباء"],
        ["رقم الفاتورة", "7781"],
      ];
      rows.forEach(([label, value], i) => {
        const y = 520 + i * 96;
        g.text(label, 840, y, { size: 26, color: "#5F6B67", rtl: true });
        const arabic = /[\u0600-\u06FF]/.test(value);
        g.text(value, arabic ? 440 : 60, y, { size: 28, weight: 600, color: "#17211E", rtl: arabic });
        g.rect(60, y + 64, 780, 1, "#E5E9E7");
      });
      g.rect(60, 1240, 780, 80, "#0E5E4E", 12);
      g.text("مشاركة الإيصال", 450, 1262, { size: 28, weight: 600, color: "#FFFFFF", rtl: true, center: true });
    },
  },
  {
    key: "call",
    tags: ["Q4"],
    app: "Meetings",
    title: "Weekly sync | Meetings",
    minutesAgo: 60 * 24 * 8,
    width: 3440,
    height: 1440,
    draw(g) {
      g.fill("#202124");
      g.text("Weekly sync", 40, 24, { size: 28, weight: 600, color: "#E8EAED" });
      ["Mona", "Karim", "You"].forEach((name, i) => {
        const y = 90 + i * 420;
        g.rect(40, y, 700, 400, "#3C4043", 12);
        g.circle(390, y + 190, 80, ["#8E9AB8", "#7C9A8E", "#B69A8A"][i]);
        g.text(name, 64, y + 352, { size: 26, color: "#E8EAED" });
      });
      g.rect(780, 90, 2620, 1240, "#FFFFFF", 12);
      g.text("Invoice review: Q4", 880, 200, { size: 80, weight: 700, color: "#1D2B36" });
      ["Late invoices down from 14 to 6", "New payment reminder in December", "Next review on 12 January"].forEach((line, i) =>
        g.text(line, 900, 380 + i * 110, { size: 48, color: "#3B4752" }),
      );
      for (let i = 0; i < 5; i += 1) g.circle(1520 + i * 100, 1388, 28, i === 4 ? "#D93025" : "#3C4043");
    },
  },
  {
    key: "notes",
    app: "Browser",
    title: "Release notes - Browser",
    minutesAgo: 60 * 24 * 12,
    width: 1080,
    height: 5200,
    draw(g) {
      g.fill("#FFFFFF");
      g.text("Release notes", 60, 80, { size: 60, weight: 700, color: "#15191E" });
      const versions = [
        ["Version 2.4", ["Fixed a crash when exporting invoices", "Faster search on large folders", "Dark mode for the settings page"]],
        ["Version 2.3", ["New keyboard shortcuts", "Arabic interface", "Smaller installer"]],
        ["Version 2.2", ["Sync now pauses on metered networks", "Better scaling on 4K screens"]],
        ["Version 2.1", ["Printing works again", "Fixed blurry icons"]],
        ["Version 2.0", ["A new look", "Tabs", "Import from older versions"]],
        ["Version 1.9", ["Bug fixes"]],
      ];
      let y = 240;
      for (const [title, items] of versions) {
        g.text(title, 60, y, { size: 44, weight: 600, color: "#15191E" });
        y += 90;
        for (const item of items) {
          g.circle(78, y + 22, 6, "#15191E");
          g.text(item, 104, y, { size: 32, color: "#39424D" });
          y += 64;
        }
        y += 520;
      }
    },
  },
  {
    key: "photo",
    app: "Photos",
    title: "Lake.jpg - Photos",
    minutesAgo: 60 * 24 * 21,
    width: 1920,
    height: 1080,
    draw(g) {
      g.gradient([[0, "#9CC3E4"], [0.6, "#E9D7C1"], [1, "#C49A72"]]);
      g.poly([[0, 700], [380, 420], [640, 560], [980, 300], [1360, 600], [1640, 460], [1920, 620], [1920, 1080], [0, 1080]], "#5E6B73");
      g.poly([[0, 820], [500, 700], [1100, 760], [1920, 720], [1920, 1080], [0, 1080]], "#3F5A55");
      g.rect(0, 900, 1920, 180, "#6F93A6");
    },
  },
];

// ---- Search over the made-up screenshots ----

const ARABIC = /[\u0600-\u06FF]/;
const fold = (text) =>
  text
    .toLowerCase()
    .replace(/[\u064B-\u065F\u0670]/g, "")
    .replace(/[أإآ]/g, "ا")
    .replace(/ى/g, "ي")
    .replace(/ة/g, "ه");

const isWordChar = (char) => /[\p{L}\p{N}]/u.test(char);

/** Character ranges in `line` where `term` matches (Latin terms at a word start). */
function matchRanges(line, term) {
  const chars = Array.from(fold(line));
  const folded = chars.join("");
  const ranges = [];
  let from = 0;
  for (;;) {
    const at = folded.indexOf(term, from);
    if (at < 0) break;
    const index = Array.from(folded.slice(0, at)).length;
    const wordStart = index === 0 || !isWordChar(chars[index - 1]);
    if (ARABIC.test(term) || /^\d+$/.test(term) || wordStart) {
      ranges.push([index, index + Array.from(term).length]);
    }
    from = at + term.length;
  }
  return ranges;
}

function pad(n) {
  return String(n).padStart(2, "0");
}

async function render(spec, now) {
  const { canvas, words, lines, g } = surface(spec.width, spec.height);
  spec.draw(g);
  const scale = Math.min(1, 480 / spec.width, 320 / spec.height);
  const small = new OffscreenCanvas(Math.round(spec.width * scale), Math.round(spec.height * scale));
  const smallCtx = small.getContext("2d");
  smallCtx.imageSmoothingQuality = "high";
  smallCtx.drawImage(canvas, 0, 0, small.width, small.height);
  const [image, thumb] = await Promise.all([
    canvas.convertToBlob({ type: "image/png" }),
    small.convertToBlob({ type: "image/jpeg", quality: 0.85 }),
  ]);
  const captured = new Date(now - spec.minutesAgo * 60_000);
  const stamp = {
    date: `${captured.getFullYear()}-${pad(captured.getMonth() + 1)}-${pad(captured.getDate())}`,
    time: `${pad(captured.getHours())}${pad(captured.getMinutes())}${pad(captured.getSeconds())}`,
  };
  stamp.time = spec.name ? `${pad(captured.getHours())}:${pad(captured.getMinutes())}:${pad(captured.getSeconds())}` : stamp.time;
  const name = spec.name ? spec.name(stamp) : `Screenshot ${stamp.date} ${stamp.time}.png`;
  const folder = spec.folder ?? "C:\\Users\\you\\Pictures\\Screenshots";
  return {
    id: SHOTS.indexOf(spec) + 1,
    path: `${folder}\\${name}`,
    name,
    folder,
    width: spec.width,
    height: spec.height,
    capturedAt: Math.floor(captured.getTime() / 1000),
    thumb: URL.createObjectURL(thumb),
    image: URL.createObjectURL(image),
    words,
    lines,
    app: spec.app ?? null,
    title: spec.title ?? null,
    tags: [...(spec.tags ?? [])],
  };
}

function search(library, query) {
  const terms = fold(query).split(/\s+/).filter(Boolean);
  const results = [];
  for (const shot of library) {
    const matchesWord = (word, term) => matchRanges(word.text, term).length > 0;
    const inClue = (term) =>
      [shot.app, shot.title, ...shot.tags].some((text) => text && matchRanges(text, term).length > 0);
    if (!terms.every((term) => shot.words.some((word) => matchesWord(word, term)) || inClue(term))) continue;
    const scored = shot.lines
      .map((line) => ({ line, ranges: terms.flatMap((term) => matchRanges(line, term)) }))
      .filter(({ ranges }) => ranges.length)
      .sort((a, b) => b.ranges.length - a.ranges.length);
    const best = scored[0];
    const marked = shot.words.filter((word) => terms.some((term) => matchesWord(word, term)));
    results.push({
      ...shot,
      snippet: best?.line ?? null,
      highlights: (best?.ranges ?? []).sort((a, b) => a[0] - b[0]),
      marks: marked.map((word) => [word.x / shot.width, word.y / shot.height, word.w / shot.width, word.h / shot.height]),
      titleHighlights: shot.title ? terms.flatMap((term) => matchRanges(shot.title, term)).sort((a, b) => a[0] - b[0]) : [],
      score: marked.length + (terms.some(inClue) ? 1 : 0),
    });
  }
  return results.sort((a, b) => b.score - a.score || b.capturedAt - a.capturedAt);
}

export async function createMock(params) {
  const now = Date.now();
  const noShots = params.has("empty") || params.has("first");
  const library = noShots ? [] : await Promise.all(SHOTS.map((spec) => render(spec, now)));
  library.sort((a, b) => b.capturedAt - a.capturedAt);

  const lang = params.get("lang") ?? "en-US";
  // Made-up settings for the Settings window. ?hotkeyTaken, ?env and ?noOcr
  // show those states.
  const settings = {
    hotkey: "Win+Shift+F",
    hotkeyWorks: !params.has("hotkeyTaken"),
    keepWindowReady: true,
    gameHint: true,
    startWithWindows: false,
    language: "auto",
    folders: [
      { path: "C:\\Users\\Sam\\Pictures\\Screenshots", found: true },
      { path: "C:\\Users\\Sam\\Videos\\Captures", found: true },
      { path: "E:\\Old shots", found: false },
    ],
    skipped: [],
    foldersFromEnv: params.has("env"),
    ocr: params.has("noOcr")
      ? []
      : [
          { tag: "en-US", name: "English (United States)", on: true },
          { tag: "ar-SA", name: "Arabic (Saudi Arabia)", on: true },
        ],
    games: [
      { exe: "Arena.exe", app: "Arena", choice: "auto" },
      { exe: "ChessTactics.exe", app: "Chess Tactics", choice: "game" },
      { exe: "Discord.exe", app: "Discord", choice: "notGame" },
      { exe: "obs64.exe", app: "OBS Studio", choice: "auto" },
    ],
    screenshots: 5885,
    restartNeeded: false,
  };
  let status = {
    state: params.get("status") ?? (params.has("empty") ? "idle" : "reading"),
    done: params.has("first") ? 0 : 4681,
    total: 5885,
    error: params.has("error") ? "disk full" : null,
  };
  const changeTags = (ids, change) =>
    library
      .filter((shot) => ids.includes(shot.id))
      .map((shot) => {
        shot.tags = change(shot.tags);
        return { id: shot.id, tags: [...shot.tags] };
      });
  const fail = () => {
    if (params.has("fail")) throw params.get("fail");
  };
  const listeners = [];
  const publish = () => listeners.forEach((listener) => listener({ ...status }));
  setInterval(() => {
    if (status.state !== "reading") return;
    status.done = Math.min(status.total, status.done + 3);
    if (status.done === status.total) status.state = "idle";
    publish();
  }, 1500);

  const strip = ({ words, lines, ...hit }) => ({ ...hit, snippet: null, highlights: [], marks: [], titleHighlights: [] });
  const clean = ({ words, lines, score, ...hit }) => hit;
  // The real app sends word boxes for the top 40; the mock sends 4, so the
  // fetch-as-you-scroll path gets exercised with only 16 screenshots.
  const EAGER_MARKS = 4;

  return {
    init: async () => ({
      language: lang === "ar" ? "ar-EG" : lang,
      theme: params.get("theme") ?? undefined,
      // ?acrylic shows the translucent look (with nothing behind it to blur).
      backdrop: params.has("acrylic"),
      query: params.get("q") ?? "",
      keys: ["copy", "copyText", "open", "reveal", "close"],
      notices: [
        params.has("win10") && "win10",
        params.has("noocr") && "noOcr",
        params.has("badsettings") && "settings",
      ].filter(Boolean),
      folders: ["C:\\Users\\you\\Pictures\\Screenshots", "C:\\Users\\you\\Videos\\Captures"],
    }),
    status: async () => ({ ...status }),
    recent: async () => library.slice(0, 60).map(strip),
    search: async (query) =>
      search(library, query)
        .slice(0, 200)
        .map(clean)
        .map((hit, index) => (index < EAGER_MARKS ? hit : { ...hit, marks: null })),
    text: async (id, query) => {
      const shot = library.find((item) => item.id === id);
      if (!shot) return null;
      const terms = fold(query).split(/\s+/).filter(Boolean);
      const highlights = [];
      let offset = 0;
      for (const line of shot.lines) {
        for (const term of terms) {
          for (const [start, end] of matchRanges(line, term)) highlights.push([start + offset, end + offset]);
        }
        offset += Array.from(line).length + 1;
      }
      return { text: shot.lines.join("\n"), highlights: highlights.sort((a, b) => a[0] - b[0]) };
    },
    marks: async (query, ids) =>
      search(library, query)
        .filter((hit) => ids.includes(hit.id))
        .map((hit) => ({ id: hit.id, marks: hit.marks })),
    addTag: async (ids, tag) => changeTags(ids, (tags) => (tags.some((t) => fold(t) === fold(tag)) ? tags : [...tags, tag])),
    removeTag: async (ids, tag) => changeTags(ids, (tags) => tags.filter((t) => fold(t) !== fold(tag))),
    tagSuggestions: async (id) => {
      const shot = library.find((item) => item.id === id);
      const counts = new Map();
      for (const item of library) {
        if (shot?.app && item.app !== shot.app) continue;
        for (const tag of item.tags) counts.set(tag, (counts.get(tag) ?? 0) + 1);
      }
      if (counts.size === 0) for (const item of library) for (const tag of item.tags) counts.set(tag, (counts.get(tag) ?? 0) + 1);
      return [...counts].sort((a, b) => b[1] - a[1]).map(([tag]) => tag);
    },
    // A made-up session: the newest screenshots, as if taken in "Arena".
    reviewSession: async () => {
      if (params.has("noreview")) return null;
      const shots = library.slice(0, 7).map(({ words, lines, ...shot }) => shot);
      return {
        session: { id: 1, app: "Arena", exe: "Arena.exe", startedAt: shots.at(-1).capturedAt, endedAt: shots[0].capturedAt },
        shots: shots.reverse(),
        suggestions: ["Ace", "Clutch", "Ranked", "Funny"],
      };
    },
    finishReview: async () => {},
    // The newest screenshot, as if just taken in "Arena".
    quickTag: async () => {
      if (params.has("gone")) return null;
      const { words, lines, ...shot } = library[0];
      return { shot: { ...shot, app: "Arena", tags: [...shot.tags] }, suggestions: ["Ace", "Clutch", "Ranked", "Funny", "Bug"] };
    },
    closeQuickTag: async () => {},
    removeFromSearch: async (id) => {
      const index = library.findIndex((item) => item.id === id);
      if (index >= 0) library.splice(index, 1);
    },
    getSettings: async () => structuredClone(settings),
    setSetting: async (name, value) => {
      if (name === "ocrLanguages") for (const language of settings.ocr) language.on = value.includes(language.tag);
      else if (name === "gameChoice") settings.games.find((game) => game.exe === value.exe).choice = value.choice;
      else settings[name] = value;
      if (name === "language") settings.restartNeeded = true;
      return structuredClone(settings);
    },
    // Win+Shift+K stands in for a shortcut another app has.
    setHotkey: async (label) => {
      if (label === "Win+Shift+K") throw "taken";
      Object.assign(settings, { hotkey: label, hotkeyWorks: true });
      return structuredClone(settings);
    },
    addFolder: async () => {
      settings.folders.push({ path: "D:\\Games\\Captures", found: true });
      return structuredClone(settings);
    },
    removeFolder: async (path) => {
      settings.folders = settings.folders.filter((folder) => folder.path !== path);
      return structuredClone(settings);
    },
    skipFolder: async () => {
      settings.skipped.push({ path: "C:\\Users\\Sam\\Pictures\\Screenshots\\Work", found: true });
      return structuredClone(settings);
    },
    unskipFolder: async (path) => {
      settings.skipped = settings.skipped.filter((folder) => folder.path !== path);
      return structuredClone(settings);
    },
    // ?fail=clearing: the indexer is still busy when the wait runs out.
    clearIndex: async () => {
      fail();
      settings.screenshots = 0;
      return structuredClone(settings);
    },
    restartApp: async () => {},
    searchInstead: async () => {},
    resume: async () => {
      status.state = "reading";
      publish();
    },
    dismissNotice: async () => {},
    openLanguageSettings: async () => {},
    hide: async () => {},
    copyImage: async () => fail(),
    copyText: async () => fail(),
    openFile: async () => fail(),
    revealFile: async () => fail(),
    onStatus: (listener) => listeners.push(listener),
    onShown: () => {},
    onQuickTag: () => {},
  };
}
