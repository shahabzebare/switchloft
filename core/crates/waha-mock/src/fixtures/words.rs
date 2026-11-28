//! Project-owned phrases for the 10k chat. Written for Switchloft; nothing is
//! copied from books or websites (spec P0-08, design notes).

pub(crate) const ENGLISH: &[&str] = &[
    "good morning",
    "see you at ten",
    "the build is green",
    "can you check the draft?",
    "running a bit late",
    "thanks for the quick reply",
    "let's move the call to friday",
    "lunch is on me",
    "the photos are in the shared folder",
    "I'll send the notes tonight",
    "did the package arrive?",
    "great idea",
    "please review before noon",
    "the meeting room is booked",
    "happy birthday!",
    "we need to update the plan",
    "almost there",
    "sounds good to me",
    "where should we meet?",
    "the link works now",
    "on my way",
    "sorry for the delay",
    "the price looks fair",
    "everyone agreed",
    "the first draft is ready",
    "coffee after the meeting?",
    "the train is delayed",
    "I fixed the typo",
    "check the second page",
    "we start on sunday",
    "back in five minutes",
    "that was fast",
    "who has the keys?",
    "nice work everyone",
    "my battery is almost empty",
    "the new design looks clean",
];

pub(crate) const ARABIC: &[&str] = &[
    "صباح الخير",
    "مساء الخير",
    "كيف حالك اليوم؟",
    "أنا بخير، شكراً",
    "هل وصلت الرسالة؟",
    "سأتصل بك لاحقاً",
    "الاجتماع غداً الساعة العاشرة",
    "لا تنسَ الملف",
    "أرسلت لك الصور",
    "الطقس جميل اليوم",
    "متى تصل؟",
    "أنا في الطريق",
    "تم الإرسال بنجاح",
    "شكراً جزيلاً على المساعدة",
    "هذه فكرة ممتازة",
    "نحتاج إلى مراجعة الخطة",
    "سأكون هناك بعد قليل",
    "هل يمكنك التأكد من ذلك؟",
    "العشاء جاهز",
    "مبروك على النجاح",
    "لنلتقِ في المقهى",
    "الرابط لا يعمل عندي",
    "أعتذر عن التأخير",
    "سنبدأ العمل يوم الأحد",
    "أين نلتقي؟",
    "السعر مناسب جداً",
    "أحتاج إلى بعض الوقت",
    "أراك قريباً",
    "هذا رائع",
    "الملاحظات في المستند",
    "انتهيت من المهمة",
    "هل الجميع موافق؟",
    "يرجى المراجعة قبل الظهر",
    "وصلت الطلبية اليوم",
    "كل عام وأنتم بخير",
    "ما رأيك في التصميم الجديد؟",
];

/// Single words to wrap in a format marker.
pub(crate) const ENGLISH_WORDS: &[&str] = &[
    "today",
    "important",
    "draft",
    "tomorrow",
    "budget",
    "urgent",
    "photos",
    "release",
];

pub(crate) const ARABIC_WORDS: &[&str] = &["اليوم", "مهم", "غداً", "الخطة", "الصور", "عاجل"];

pub(crate) const CODE_LINES: &[&str] = &[
    "let total = items.len();",
    "SELECT id FROM chats LIMIT 20;",
    "git pull --rebase",
    "flutter test --exclude-tags golden",
    "curl -s localhost:3000/ping",
];

pub(crate) const INLINE_CODE: &[&str] = &["limit=50", "main", "v2", "config.json", "ack"];

pub(crate) const EMOJI: &[&str] = &[
    "😀", "😂", "🙏", "👍", "❤️", "🎉", "🔥", "😅", "🤔", "👀", "✅", "☕", "🌙", "📎", "🚗",
];

pub(crate) const FLAGS: &[&str] = &["🇮🇶", "🇸🇦", "🇪🇬", "🇯🇴", "🇦🇪", "🇬🇧", "🇺🇸", "🇩🇪", "🇫🇷", "🇹🇷"];

/// Reserved example domains (RFC 2606), so no link points at a real site.
pub(crate) const LINK_BASES: &[&str] = &[
    "https://example.com/notes/",
    "https://example.org/docs/",
    "https://www.example.net/share/",
];
