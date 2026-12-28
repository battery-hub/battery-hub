// Turns a piece of Battery Hub's English into the chosen language: an exact match in
// i18n-strings.js first, then the patterns below for text with numbers or names in it. Anything
// unknown comes back unchanged, so a missing translation shows English rather than nothing.
// Pure: loaded as a plain script by the windows (after i18n-strings.js) and required by the main
// process for the tray and notifications.
const BH_LANGS = ['en', 'es', 'zh', 'he', 'pt', 'ru', 'fr'];

// 'system' or a missing setting follows the Windows display language.
function resolveLanguage(setting, locale) {
  if (BH_LANGS.includes(setting)) return setting;
  const l = String(locale || '').toLowerCase();
  if (l.startsWith('es')) return 'es';
  if (l.startsWith('ru')) return 'ru';
  if (/^fr(?:[-_]|$)/.test(l)) return 'fr'; // fr-FR, fr-BE, fr-CA, fr-CH...
  if (l.startsWith('zh')) return 'zh';
  if (l.startsWith('he') || l.startsWith('iw')) return 'he';
  if (/^pt(?:[-_]|$)/.test(l)) return 'pt'; // pt-BR, and pt-PT too: better than English
  return 'en';
}

// "1d 16h", "40s", "~7h": the short durations the app writes.
const UNITS = {
  es: { d: ' d', h: ' h', m: ' min', s: ' s' },
  zh: { d: '天', h: '小时', m: '分钟', s: '秒' },
  he: { d: ' ימ׳', h: ' שע׳', m: ' דק׳', s: ' שנ׳' },
  pt: { d: ' d', h: ' h', m: ' min', s: ' s' },
  ru: { d: ' дн.', h: ' ч', m: ' мин', s: ' сек.' },
  fr: { d: ' j', h: ' h', m: ' min', s: ' s' },
};
function duration(text, lang) {
  return text.replace(/(\d+)([dhms])\b/g, (all, n, unit) => n + UNITS[lang][unit]);
}

// "just now", "5 min ago", "3 h ago", "4 days ago": how diagnostics.js says when a device was last read.
const JUST_NOW = { es: 'ahora mismo', zh: '刚刚', he: 'ממש עכשיו', pt: 'agora mesmo' };
function checkAgo(text, lang = 'pt') {
  if (text === 'just now') return JUST_NOW[lang];
  const m = text.match(/^(\d+) (min|h|days) ago$/);
  if (!m) return text;
  if (lang === 'es') return `hace ${m[1]} ${m[2] === 'days' ? (m[1] === '1' ? 'día' : 'días') : m[2]}`;
  if (lang === 'zh') return `${m[1]}${{ min: '分钟', h: '小时', days: '天' }[m[2]]}前`;
  if (lang === 'he') return `לפני ${m[1]} ${{ min: 'דק׳', h: 'שע׳', days: 'ימים' }[m[2]]}`;
  return `há ${m[1]} ${m[2] === 'days' ? (m[1] === '1' ? 'dia' : 'dias') : m[2]}`;
}

// [pattern, { lang: (match) => text }]
const PATTERNS = [
  [/^Updated (\d+[dhms]) ago$/, {
    es: (m, l) => `Actualizado hace ${duration(m[1], l)}`,
    zh: (m, l) => `${duration(m[1], l)}前更新`,
    he: (m, l) => `עודכן לפני ${duration(m[1], l)}`,
    pt: (m, l) => `Atualizado há ${duration(m[1], l)}`,
  }],
  [/^(\d+[dhms]) ago$/, {
    es: (m, l) => `hace ${duration(m[1], l)}`,
    zh: (m, l) => `${duration(m[1], l)}前`,
    he: (m, l) => `לפני ${duration(m[1], l)}`,
    pt: (m, l) => `há ${duration(m[1], l)}`,
  }],
  [/^~((?:\d+[dhm] ?)+) left$/, {
    es: (m, l) => `Quedan ~${duration(m[1], l)}`,
    zh: (m, l) => `剩余约 ${duration(m[1], l)}`,
    he: (m, l) => `נותרו ~${duration(m[1], l)}`,
    pt: (m, l) => `Restam ~${duration(m[1], l)}`,
  }],
  [/^~((?:\d+[dhm] ?)+)$/, {
    es: (m, l) => `~${duration(m[1], l)}`,
    zh: (m, l) => `约 ${duration(m[1], l)}`,
    he: (m, l) => `~${duration(m[1], l)}`,
    pt: (m, l) => `~${duration(m[1], l)}`,
  }],
  [/^([\d.]+)% a day$/, { es: (m) => `${m[1]}% al día`, zh: (m) => `每天 ${m[1]}%`, he: (m) => `${m[1]}% ביום`, pt: (m) => `${m[1]}% por dia` }],
  [/^([\d.]+)% an hour$/, { es: (m) => `${m[1]}% por hora`, zh: (m) => `每小时 ${m[1]}%`, he: (m) => `${m[1]}% בשעה`, pt: (m) => `${m[1]}% por hora` }],
  [/^Same as Settings \((\d+)%\)$/, {
    es: (m) => `Igual que en Ajustes (${m[1]}%)`,
    zh: (m) => `与设置相同（${m[1]}%）`,
    he: (m) => `כמו בהגדרות (${m[1]}%)`,
    pt: (m) => `Igual às Configurações (${m[1]}%)`,
  }],
  [/^Same as Settings \((\d+) days?\)$/, {
    es: (m) => `Igual que en Ajustes (${m[1]} ${m[1] === '1' ? 'día' : 'días'})`,
    zh: (m) => `与设置相同（${m[1]} 天）`,
    he: (m) => `כמו בהגדרות (${m[1] === '1' ? 'יום אחד' : `${m[1]} ימים`})`,
    pt: (m) => `Igual às Configurações (${m[1]} ${m[1] === '1' ? 'dia' : 'dias'})` }],
  [/^Charging, (\d+)%$/, { es: (m) => `Cargando, ${m[1]}%`, zh: (m) => `充电中，${m[1]}%`, he: (m) => `בטעינה, ${m[1]}%`, pt: (m) => `Carregando, ${m[1]}%` }],
  [/^(\d+) hidden devices?$/, {
    es: (m) => (m[1] === '1' ? '1 dispositivo oculto' : `${m[1]} dispositivos ocultos`),
    zh: (m) => `${m[1]} 个隐藏的设备`,
    he: (m) => (m[1] === '1' ? 'מכשיר מוסתר אחד' : `${m[1]} מכשירים מוסתרים`),
    pt: (m) => (m[1] === '1' ? '1 dispositivo oculto' : `${m[1]} dispositivos ocultos`),
  }],
  [/^(.*) · (\d+) channels?$/, {
    es: (m) => `${m[1]} · ${m[2]} ${m[2] === '1' ? 'canal' : 'canales'}`,
    zh: (m) => `${m[1]} · ${m[2]} 个通道`,
    he: (m) => `${m[1]} · ${m[2] === '1' ? 'ערוץ אחד' : `${m[2]} ערוצים`}`,
    pt: (m) => `${m[1]} · ${m[2]} ${m[2] === '1' ? 'canal' : 'canais'}`,
  }],
  [/^Version (\S+)$/, { es: (m) => `Versión ${m[1]}`, zh: (m) => `版本 ${m[1]}`, he: (m) => `גרסה ${m[1]}`, pt: (m) => `Versão ${m[1]}` }],
  [/^Update available: (v\S+)$/, {
    es: (m) => `Actualización disponible: ${m[1]}`,
    zh: (m) => `有可用更新：${m[1]}`,
    he: (m) => `עדכון זמין: ${m[1]}`,
    pt: (m) => `Atualização disponível: ${m[1]}`,
  }],
  [/^Update ready: (v\S+)$/, {
    es: (m) => `Actualización lista: ${m[1]}`,
    zh: (m) => `更新已就绪：${m[1]}`,
    he: (m) => `העדכון מוכן: ${m[1]}`,
    pt: (m) => `Atualização pronta: ${m[1]}`,
  }],
  [/^Set up (.+)$/, { es: (m) => `Configurar ${m[1]}`, zh: (m) => `设置 ${m[1]}`, he: (m) => `הגדרת ${m[1]}`, pt: (m) => `Configurar ${m[1]}` }],
  [/^(.+): open details$/, {
    es: (m) => `${m[1]}: abrir detalles`,
    zh: (m) => `${m[1]}：打开详情`,
    he: (m) => `${m[1]}: פתיחת פרטים`,
    pt: (m) => `${m[1]}: abrir detalhes`,
  }],
  // notifications (Portuguese words them so the device's gender never matters)
  [/^(.+) is at (\d+)%\. Time to charge\.$/, {
    es: (m) => `${m[1]} está al ${m[2]}%. Hora de cargarlo.`,
    zh: (m) => `${m[1]} 电量为 ${m[2]}%，该充电了。`,
    he: (m) => `${m[1]} ב-${m[2]}%. הגיע הזמן לטעון.`,
    pt: (m) => `${m[1]} está com ${m[2]}%. Hora de carregar.`,
  }],
  [/^(.+) is charging \((\d+)%\)\.$/, {
    es: (m) => `${m[1]} se está cargando (${m[2]}%).`,
    zh: (m) => `${m[1]} 正在充电（${m[2]}%）。`,
    he: (m) => `${m[1]} בטעינה (${m[2]}%).`,
    pt: (m) => `Carregando: ${m[1]} (${m[2]}%).`,
  }],
  [/^(.+) is charged \((\d+)%\)\.$/, {
    es: (m) => `${m[1]} está cargado (${m[2]}%).`,
    zh: (m) => `${m[1]} 已充满（${m[2]}%）。`,
    he: (m) => `${m[1]} טעון (${m[2]}%).`,
    pt: (m) => `Carga completa: ${m[1]} (${m[2]}%).`,
  }],
  // The old reading alert (notifier.js).
  [/^(.+): last reading (\d+) days? ago\. The next one comes when Battery Hub can read it again\.$/, {
    es: (m) => `${m[1]}: última lectura hace ${m[2]} ${m[2] === '1' ? 'día' : 'días'}. La próxima llegará cuando Battery Hub pueda volver a leerlo.`,
    zh: (m) => `${m[1]}：上次读数在 ${m[2]} 天前。Battery Hub 再次读到该设备时会更新。`,
    he: (m) => `${m[1]}: הקריאה האחרונה הייתה לפני ${m[2] === '1' ? 'יום' : `${m[2]} ימים`}. הבאה תגיע כש-Battery Hub יוכל לקרוא אותו שוב.`,
    pt: (m) => `${m[1]}: última leitura há ${m[2]} ${m[2] === '1' ? 'dia' : 'dias'}. A próxima virá quando o Battery Hub conseguir lê-lo de novo.`,
  }],
  // The check in Settings > Help (diagnostics.js).
  [/^All (\d+) files match what was shipped\.$/, {
    es: (m) => `Los ${m[1]} archivos coinciden con los originales.`,
    zh: (m) => `全部 ${m[1]} 个文件与发布版本一致。`,
    he: (m) => `כל ${m[1]} הקבצים זהים למקור.`,
    pt: (m) => `Todos os ${m[1]} arquivos são iguais aos do pacote original.` }],
  [/^(\d+) of (\d+) files are missing or changed\.$/, {
    es: (m) => `Faltan o han cambiado ${m[1]} de ${m[2]} archivos.`,
    zh: (m) => `${m[2]} 个文件中有 ${m[1]} 个缺失或被更改。`,
    he: (m) => `${m[1]} מתוך ${m[2]} קבצים חסרים או שונו.`,
    pt: (m) => `${m[1]} de ${m[2]} arquivos estão ausentes ou alterados.` }],
  [/^You have (\S+), the latest version\.$/, {
    es: (m) => `Tienes la ${m[1]}, la última versión.`,
    zh: (m) => `您使用的是最新版本 ${m[1]}。`,
    he: (m) => `מותקנת ${m[1]}, הגרסה העדכנית.`,
    pt: (m) => `Você tem a ${m[1]}, a versão mais recente.` }],
  [/^You have (\S+)\. The latest is (\S+)\.$/, {
    es: (m) => `Tienes la ${m[1]}. La última es la ${m[2]}.`,
    zh: (m) => `您使用的是 ${m[1]}，最新版本是 ${m[2]}。`,
    he: (m) => `מותקנת ${m[1]}. העדכנית היא ${m[2]}.`,
    pt: (m) => `Você tem a ${m[1]}. A mais recente é a ${m[2]}.` }],
  [/^You have (\S+)\. Couldn't reach GitHub to compare\.$/, {
    es: (m) => `Tienes la ${m[1]}. No se ha podido conectar con GitHub para comparar.`,
    zh: (m) => `您使用的是 ${m[1]}，无法连接 GitHub 进行比较。`,
    he: (m) => `מותקנת ${m[1]}. לא ניתן להתחבר ל-GitHub כדי להשוות.`,
    pt: (m) => `Você tem a ${m[1]}. Não foi possível acessar o GitHub para comparar.` }],
  [/^Working: found (\d+) devices? in (\d+) ms\.$/, {
    es: (m) => `Funciona: ${m[1] === '1' ? '1 dispositivo encontrado' : `${m[1]} dispositivos encontrados`} en ${m[2]} ms.`,
    zh: (m) => `正常：在 ${m[2]} 毫秒内找到 ${m[1]} 个设备。`,
    he: (m) => `תקין: ${m[1] === '1' ? 'נמצא מכשיר אחד' : `נמצאו ${m[1]} מכשירים`} תוך ${m[2]} אלפיות שנייה.`,
    pt: (m) => `Funcionando: ${m[1] === '1' ? '1 dispositivo encontrado' : `${m[1]} dispositivos encontrados`} em ${m[2]} ms.`,
  }],
  [/^Working: Windows has a battery reading for (\d+) devices?\.$/, {
    es: (m) => `Funciona: Windows tiene la lectura de batería de ${m[1] === '1' ? '1 dispositivo' : `${m[1]} dispositivos`}.`,
    zh: (m) => `正常：Windows 有 ${m[1]} 个设备的电量读数。`,
    he: (m) => `תקין: ל-Windows יש קריאת סוללה של ${m[1] === '1' ? 'מכשיר אחד' : `${m[1]} מכשירים`}.`,
    pt: (m) => `Funcionando: o Windows tem leitura de bateria de ${m[1] === '1' ? '1 dispositivo' : `${m[1]} dispositivos`}.`,
  }],
  [/^(\d+) in the last week\.$/, {
    es: (m) => `${m[1]} en la última semana.`,
    zh: (m) => `最近一周 ${m[1]} 个。`,
    he: (m) => `${m[1]} בשבוע האחרון.`,
    pt: (m) => `${m[1]} na última semana.` }],
  // Recent errors with whole-app ends from outside left out of the count (diagnostics.js checkCrashes).
  [/^(.+?) The app was ended from outside (\d+) times? \(Windows shutting down, or ended in Task Manager\), which isn't counted\.$/, {
    es: (m, l) => `${bhTranslate(m[1], l)} La app se cerró desde fuera ${m[2] === '1' ? '1 vez' : `${m[2]} veces`} (Windows al apagarse o el Administrador de tareas), y eso no se cuenta.`,
    zh: (m, l) => `${bhTranslate(m[1], l)} 应用被从外部结束 ${m[2]} 次（Windows 关机或任务管理器），不计入其中。`,
    he: (m, l) => `${bhTranslate(m[1], l)} האפליקציה נסגרה מבחוץ ${m[2] === '1' ? 'פעם אחת' : `${m[2]} פעמים`} (כיבוי של Windows או מנהל המשימות), וזה לא נספר.`,
    pt: (m, l) => `${bhTranslate(m[1], l)} O app foi encerrado de fora ${m[2] === '1' ? '1 vez' : `${m[2]} vezes`}`
      + ' (o Windows desligando ou encerrado no Gerenciador de Tarefas), e isso não conta.',
  }],
  [/^Last read (.+)\.$/, {
    es: (m, l) => `Última lectura ${checkAgo(m[1], l)}.`,
    zh: (m, l) => `上次读取：${checkAgo(m[1], l)}。`,
    he: (m, l) => `נקרא לאחרונה ${checkAgo(m[1], l)}.`,
    pt: (m) => `Última leitura ${checkAgo(m[1])}.` }],
  [/^Didn't answer, so it may be asleep\. Last read (.+)\.$/, {
    es: (m, l) => `No ha respondido, así que puede estar en reposo. Última lectura ${checkAgo(m[1], l)}.`,
    zh: (m, l) => `没有响应，可能处于休眠状态。上次读取：${checkAgo(m[1], l)}。`,
    he: (m, l) => `לא הגיב, אז ייתכן שהוא במנוחה. נקרא לאחרונה ${checkAgo(m[1], l)}.`,
    pt: (m) => `Não respondeu, então pode estar em repouso. Última leitura ${checkAgo(m[1])}.`,
  }],
  [/^Can't read it: (.+)$/, {
    es: (m) => `No se puede leer: ${m[1]}`,
    zh: (m) => `无法读取：${m[1]}`,
    he: (m) => `לא ניתן לקרוא: ${m[1]}`,
    pt: (m) => `Não foi possível ler: ${m[1]}` }],
  [/^The check couldn't finish: (.+)$/, {
    es: (m, l) => `La comprobación no ha podido terminar: ${bhTranslate(m[1], l)}`,
    zh: (m, l) => `检查未能完成：${bhTranslate(m[1], l)}`,
    he: (m, l) => `הבדיקה לא הסתיימה: ${bhTranslate(m[1], l)}`,
    pt: (m, l) => `A verificação não pôde terminar: ${bhTranslate(m[1], l)}` }],
  [/^(Opens GitHub with the report filled in|Your browser opened with the report filled in)\. Nothing is posted until you submit it there\. You need a free GitHub account\. Issues are public, so your user name, device serials and Bluetooth details are left out\.( This report is too long for a link, so the full version is also copied for you to paste in\.)?$/, {
    es: (m) => `${m[1].startsWith('Opens') ? 'Abre GitHub con el informe ya rellenado.' : 'El navegador se ha abierto con el informe ya rellenado.'} No se publica nada hasta que lo envíes allí. Necesitas una cuenta gratuita de GitHub. Las issues son públicas, así que no se incluyen tu nombre de usuario, los números de serie ni los datos de Bluetooth.${m[2] ? ' El informe es demasiado largo para un enlace, así que también se ha copiado la versión completa para que la pegues.' : ''}`,
    zh: (m) => `${m[1].startsWith('Opens') ? '打开 GitHub 并填好报告。' : '浏览器已打开并填好报告。'}在您提交之前不会发布任何内容。您需要一个免费的 GitHub 账号。issue 是公开的，因此不包含您的用户名、设备序列号和蓝牙信息。${m[2] ? '报告太长，无法放入链接，因此完整版本也已复制，供您粘贴。' : ''}`,
    he: (m) => `${m[1].startsWith('Opens') ? 'פותח את GitHub עם הדוח מלא.' : 'הדפדפן נפתח עם הדוח מלא.'} שום דבר לא מתפרסם עד שתשלחו אותו שם. נדרש חשבון GitHub חינמי. ה-issues ציבוריים, ולכן שם המשתמש, המספרים הסידוריים ופרטי ה-Bluetooth לא נכללים.${m[2] ? ' הדוח ארוך מדי לקישור, ולכן הגרסה המלאה גם הועתקה כדי שתדביקו אותה.' : ''}`,
    pt: (m) => (m[1].startsWith('Opens') ? 'Abre o GitHub com o relatório preenchido.' : 'O navegador abriu com o relatório preenchido.')
      + ' Nada é publicado até você enviá-lo lá. Você precisa de uma conta gratuita no GitHub.'
      + ' As issues são públicas, por isso seu nome de usuário, os números de série dos dispositivos e os dados de Bluetooth ficam de fora.'
      + (m[2] ? ' Este relatório é grande demais para um link, então a versão completa também foi copiada para você colar.' : ''),
  }],
  // The rest of the Help panel (support.js): reports that were already sent, and errors with a reason.
  [/^Open report #(\d+)$/, {
    es: (m) => `Abrir informe #${m[1]}`,
    zh: (m) => `打开报告 #${m[1]}`,
    he: (m) => `פתיחת דוח #${m[1]}`,
    pt: (m) => `Abrir relatório #${m[1]}` }],
  [/^Someone with the same device opened report #(\d+)\. Add yours to it instead of starting a new one\.$/, {
    es: (m) => `Alguien con el mismo dispositivo abrió el informe #${m[1]}. Añade el tuyo allí en lugar de empezar uno nuevo.`,
    zh: (m) => `有人用同样的设备提交了报告 #${m[1]}。请把您的内容加到那里，不必新建报告。`,
    he: (m) => `מישהו עם אותו מכשיר פתח את דוח #${m[1]}. הוסיפו את שלכם אליו במקום לפתוח חדש.`,
    pt: (m) => `Alguém com o mesmo dispositivo abriu o relatório #${m[1]}. Adicione o seu a ele em vez de começar um novo.`,
  }],
  [/^This device was looked at in report #(\d+), which has the answer\. Add yours there if something changed\.$/, {
    es: (m) => `Este dispositivo se estudió en el informe #${m[1]}, que tiene la respuesta. Añade allí el tuyo si algo ha cambiado.`,
    zh: (m) => `此设备已在报告 #${m[1]} 中分析过，答案在那里。如有变化，请在那里补充。`,
    he: (m) => `המכשיר הזה נבדק בדוח #${m[1]}, ושם נמצאת התשובה. הוסיפו שם את שלכם אם משהו השתנה.`,
    pt: (m) => `Este dispositivo foi analisado no relatório #${m[1]}, que tem a resposta. Adicione o seu lá se algo mudou.`,
  }],
  [/^Battery Hub opened a report on it (.+)\. Add anything new as a comment there\.$/, {
    es: (m) => `Battery Hub abrió un informe sobre él: ${m[1]}. Añade cualquier novedad allí como comentario.`,
    zh: (m) => `Battery Hub 已为它打开报告（${m[1]}）。如有新情况，请在那里评论。`,
    he: (m) => `Battery Hub פתח עליו דוח: ${m[1]}. הוסיפו שם כל דבר חדש כתגובה.`,
    pt: (m) => `O Battery Hub abriu um relatório sobre ele em ${m[1]}. Adicione qualquer novidade como comentário lá.`,
  }],
  [/^(.+) This problem may already be fixed\. Update, then scan again\.$/, {
    es: (m, l) => `${bhTranslate(m[1], l)} Puede que este problema ya esté corregido. Actualiza y busca otra vez.`,
    zh: (m, l) => `${bhTranslate(m[1], l)} 此问题可能已修复。请更新后再次扫描。`,
    he: (m, l) => `${bhTranslate(m[1], l)} ייתכן שהבעיה כבר תוקנה. עדכנו וסרקו שוב.`,
    pt: (m, l) => `${bhTranslate(m[1], l)} Este problema pode já ter sido corrigido. Atualize e busque de novo.`,
  }],
  [/^The report couldn't be made: (.+)$/, {
    es: (m, l) => `No se ha podido crear el informe: ${bhTranslate(m[1], l)}`,
    zh: (m, l) => `无法生成报告：${bhTranslate(m[1], l)}`,
    he: (m, l) => `לא ניתן ליצור את הדוח: ${bhTranslate(m[1], l)}`,
    pt: (m, l) => `Não foi possível criar o relatório: ${bhTranslate(m[1], l)}` }],
  [/^The form couldn't be opened: (.+)$/, {
    es: (m, l) => `No se ha podido abrir el formulario: ${bhTranslate(m[1], l)}`,
    zh: (m, l) => `无法打开表单：${bhTranslate(m[1], l)}`,
    he: (m, l) => `לא ניתן לפתוח את הטופס: ${bhTranslate(m[1], l)}`,
    pt: (m, l) => `Não foi possível abrir o formulário: ${bhTranslate(m[1], l)}` }],
  [/^Opens GitHub with the device filled in, so it can be listed and built in for everyone\. Nothing is posted until you submit it there\. (.+)$/, {
    es: (m, l) => `Abre GitHub con el dispositivo ya rellenado, para que se pueda incluir en la lista y en la app para todos. No se publica nada hasta que lo envíes allí. ${bhTranslate(m[1], l)}`,
    zh: (m, l) => `打开 GitHub 并填好设备信息，以便将其加入列表并为所有人内置支持。在您提交之前不会发布任何内容。${bhTranslate(m[1], l)}`,
    he: (m, l) => `פותח את GitHub עם פרטי המכשיר, כדי שיתווסף לרשימה ולאפליקציה עבור כולם. שום דבר לא מתפרסם עד שתשלחו אותו שם. ${bhTranslate(m[1], l)}`,
    pt: (m, l) => `Abre o GitHub com o dispositivo preenchido, para que ele possa ser listado e incluído para todos. Nada é publicado até você enviá-lo lá. ${bhTranslate(m[1], l)}`,
  }],
  // Set up a device: the scan and the choice of the battery value (app.js)
  [/^The scan takes (\d+) seconds\. While it runs, turn the device off and on once or twice, because many devices only report their battery at power on\. If the device has its own app, keep it open\.$/, {
    es: (m) => `La búsqueda dura ${m[1]} segundos. Mientras tanto, apaga y enciende el dispositivo una o dos veces, porque muchos solo informan de su batería al encenderse. Si el dispositivo tiene su propia app, déjala abierta.`,
    zh: (m) => `扫描需要 ${m[1]} 秒。扫描期间请将设备关闭再打开一两次，因为许多设备只在开机时报告电量。如果设备有自己的应用，请保持打开。`,
    he: (m) => `הסריקה נמשכת ${m[1]} שניות. בזמן שהיא פועלת, כבו והדליקו את המכשיר פעם או פעמיים, כי מכשירים רבים מדווחים על הסוללה רק בהדלקה. אם יש למכשיר אפליקציה משלו, השאירו אותה פתוחה.`,
    pt: (m) => `A busca leva ${m[1]} segundos. Enquanto ela roda, desligue e ligue o dispositivo uma ou duas vezes, porque muitos dispositivos só informam a bateria quando são ligados. Se o dispositivo tiver um app próprio, deixe-o aberto.`,
  }],
  [/^Scan failed: (.+)$/, {
    es: (m, l) => `La búsqueda ha fallado: ${bhTranslate(m[1], l)}`,
    zh: (m, l) => `扫描失败：${bhTranslate(m[1], l)}`,
    he: (m, l) => `הסריקה נכשלה: ${bhTranslate(m[1], l)}`,
    pt: (m, l) => `A busca falhou: ${bhTranslate(m[1], l)}` }],
  [/^Channel 0x([0-9a-f]+), (\w+) report (\d+), seen (\d+) times$/, {
    es: (m) => `Canal 0x${m[1]}, informe ${({ input: 'de entrada', feature: 'de función' })[m[2]] || m[2]} ${m[3]}, visto ${m[4]} ${m[4] === '1' ? 'vez' : 'veces'}`,
    zh: (m) => `通道 0x${m[1]}，${({ input: '输入', feature: '功能' })[m[2]] || m[2]}报告 ${m[3]}，出现 ${m[4]} 次`,
    he: (m) => `ערוץ 0x${m[1]}, דוח ${({ input: 'קלט', feature: 'תכונה' })[m[2]] || m[2]} ${m[3]}, נראה ${m[4] === '1' ? 'פעם אחת' : `${m[4]} פעמים`}`,
    pt: (m) => `Canal 0x${m[1]}, relatório ${({ input: 'de entrada', feature: 'de recurso' })[m[2]] || m[2]} ${m[3]}, visto ${m[4]} ${m[4] === '1' ? 'vez' : 'vezes'}`,
  }],
  [/^Battery from (\d+)% to (\d+)%, between (\d+)% and (\d+)%\. Use the arrow keys to read each point\.$/, {
    es: (m) => `Batería del ${m[1]}% al ${m[2]}%, entre ${m[3]}% y ${m[4]}%. Usa las flechas del teclado para leer cada punto.`,
    zh: (m) => `电量从 ${m[1]}% 到 ${m[2]}%，介于 ${m[3]}% 和 ${m[4]}% 之间。使用方向键查看每个点。`,
    he: (m) => `סוללה מ-${m[1]}% עד ${m[2]}%, בין ${m[3]}% ל-${m[4]}%. השתמשו במקשי החיצים כדי לקרוא כל נקודה.`,
    pt: (m) => `Bateria de ${m[1]}% a ${m[2]}%, entre ${m[3]}% e ${m[4]}%. Use as setas do teclado para ler cada ponto.`,
  }],
];

// Russian dynamic translations with correct plural forms for counts.
function ruPlural(n, one, few, many) {
  const v = Math.abs(Number(n));
  const mod100 = v % 100;
  if (mod100 >= 11 && mod100 <= 14) return many;
  const mod10 = v % 10;
  if (mod10 === 1) return one;
  if (mod10 >= 2 && mod10 <= 4) return few;
  return many;
}
// Localized relative-time descriptions used by Windows diagnostics.
function ruDiagnosticAgo(text) {
  if (text === 'just now') return 'только что';
  const match = text.match(/^(\d+) (min|h|days) ago$/);
  if (!match) return text;
  const count = match[1];
  const units = match[2] === 'days' ? ruPlural(count, 'день', 'дня', 'дней') : match[2] === 'h' ? 'ч' : 'мин';
  return `${count} ${units} назад`;
}

const RU_PATTERNS = [
  [/^(.+): last reading (\d+) days? ago\. The next one comes when Battery Hub can read it again\.$/, (m) => `Устройство «${m[1]}»: последние данные получены ${m[2]} ${ruPlural(m[2], 'день', 'дня', 'дней')} назад. Новые появятся, когда Battery Hub снова сможет их прочитать.`],
  [/^All (\d+) files match what was shipped\.$/, (m) => `${m[1]} ${ruPlural(m[1], 'файл соответствует', 'файла соответствуют', 'файлов соответствуют')} исходной поставке.`],
  [/^(\d+) of (\d+) files are missing or changed\.$/, (m) => `${m[1]} из ${m[2]} файлов отсутствуют или изменены.`],
  [/^You have (\S+), the latest version\.$/, (m) => `Установлена актуальная версия ${m[1]}.`],
  [/^You have (\S+)\. The latest is (\S+)\.$/, (m) => `Установлена версия ${m[1]}. Последняя версия — ${m[2]}.`],
  [/^You have (\S+)\. Couldn't reach GitHub to compare\.$/, (m) => `Установлена версия ${m[1]}. Не удалось подключиться к GitHub для проверки.`],
  [/^Working: found (\d+) devices? in (\d+) ms\.$/, (m) => `Работает: найдено ${m[1]} ${ruPlural(m[1], 'устройство', 'устройства', 'устройств')} за ${m[2]} мс.`],
  [/^Working: Windows has a battery reading for (\d+) devices?\.$/, (m) => `Работает: Windows получает данные о заряде ${m[1]} ${ruPlural(m[1], 'устройства', 'устройств', 'устройств')}.`],
  [/^(\d+) in the last week\.$/, (m) => `${m[1]} за последнюю неделю.`],
  [/^(.+?) The app was ended from outside (\d+) times? \(Windows shutting down, or ended in Task Manager\), which isn't counted\.$/, (m) => `${bhTranslate(m[1], 'ru')} Приложение было принудительно завершено ${m[2]} ${ruPlural(m[2], 'раз', 'раза', 'раз')} (при завершении работы Windows или через диспетчер задач). Эти случаи не учитываются.`],
  [/^Sent as report #(\d+)\. Replies show up in Settings → Help → Your reports, and you'll get a notification\.$/, (m) => `Отчёт №${m[1]} отправлен. Ответы появятся в разделе «Настройки → Помощь → Ваши отчёты», и вы получите уведомление.`],
  [/^Sent as report #(\d+)\. The device will be added to the list\.$/, (m) => `Отчёт №${m[1]} отправлен. Устройство будет добавлено в список.`],
  [/^It couldn't be sent: (.+)$/, (m) => `Не удалось отправить: ${bhTranslate(m[1], 'ru')}`],
  [/^Your reports couldn't be loaded: (.+)$/, (m) => `Не удалось загрузить ваши отчёты: ${bhTranslate(m[1], 'ru')}`],
  [/^Last read (.+)\.$/, (m) => `Последние данные: ${ruDiagnosticAgo(m[1])}.`],
  [/^Didn't answer, so it may be asleep\. Last read (.+)\.$/, (m) => `Устройство не отвечает, возможно, оно спит. Последние данные: ${ruDiagnosticAgo(m[1])}.`],
  [/^Can't read it: (.+)$/, (m) => `Не удаётся получить данные: ${bhTranslate(m[1], 'ru')}.`],
  [/^The form couldn't be opened: (.+)$/, (m) => `Не удалось открыть форму: ${bhTranslate(m[1], 'ru')}`],
  [/^Opens GitHub with the device filled in, so it can be listed and built in for everyone\. Nothing is posted until you submit it there\. (.+)$/, (m) => `Откроется GitHub с заполненной формой устройства, чтобы его могли добавить в общую базу. Ничего не будет опубликовано до отправки формы. ${bhTranslate(m[1], 'ru')}`],
  [/^The scan takes (\d+) seconds\. While it runs, turn the device off and on once or twice, because many devices only report their battery at power on\. If the device has its own app, keep it open\.$/, (m) => `Сканирование длится ${m[1]} ${ruPlural(m[1], 'секунду', 'секунды', 'секунд')}. За это время выключите и снова включите устройство один или два раза: некоторые устройства передают заряд только при включении. Если у устройства есть своя программа, не закрывайте её.`],
  [/^Battery from (\d+)% to (\d+)%, between (\d+)% and (\d+)%\. Use the arrow keys to read each point\.$/, (m) => `Заряд изменился с ${m[1]}% до ${m[2]}%, диапазон — от ${m[3]}% до ${m[4]}%. Используйте клавиши со стрелками для просмотра точек графика.`],
  [/^(Opens GitHub with the report filled in|Your browser opened with the report filled in)\. Nothing is posted until you submit it there\. You need a free GitHub account\. Issues are public, so your user name, device serials and Bluetooth details are left out\.( This report is too long for a link, so the full version is also copied for you to paste in\.)?$/, (m) => (m[1].startsWith('Opens') ? 'Откроется GitHub с подготовленным отчётом.' : 'В браузере открыт GitHub с подготовленным отчётом.') + ' Ничего не будет опубликовано, пока вы не отправите отчёт. Для отправки нужен бесплатный аккаунт GitHub. Обращения общедоступны, поэтому имя пользователя, серийные номера и данные Bluetooth исключены.' + (m[2] ? ' Отчёт слишком длинный для ссылки, поэтому полный текст скопирован в буфер обмена.' : '')],
  [/^Scan failed: (.+)$/, (m) => `Ошибка сканирования: ${bhTranslate(m[1], 'ru')}`],
  [/^Channel 0x([0-9a-fA-F]+), (input|output|feature) report (\d+), seen (\d+) times$/, (m) => {
    const kind = { input: 'входящий', output: 'исходящий', feature: 'служебный' }[m[2]];
    return `Канал 0x${m[1]}, ${kind} отчёт ${m[3]}, получен ${m[4]} ${ruPlural(m[4], 'раз', 'раза', 'раз')}`;
  }],
  [/^Open report #(\d+)$/, (m) => `Открыть отчёт №${m[1]}`],
  [/^(.+) This problem may already be fixed\. Update, then scan again\.$/, (m) => `${bhTranslate(m[1], 'ru')} Возможно, проблему уже исправили. Обновите программу и повторите сканирование.`],
  [/^Someone with the same device opened report #(\d+)\. Add yours to it instead of starting a new one\.$/, (m) => `Для такого устройства уже есть обращение №${m[1]}. Добавьте информацию туда, а не создавайте новое.`],
  [/^This device was looked at in report #(\d+), which has the answer\. Add yours there if something changed\.$/, (m) => `Устройство уже рассматривали в обращении №${m[1]}. Если появились новые сведения, добавьте их туда.`],
  [/^Battery Hub opened a report on it (.+)\. Add anything new as a comment there\.$/, (m) => `Battery Hub создал обращение ${m[1]}. Новые сведения можно добавить в комментарий.`],
  [/^The report couldn't be made: (.+)$/, (m) => `Не удалось подготовить отчёт: ${bhTranslate(m[1], 'ru')}`],
  [/^The check couldn't finish: (.+)$/, (m) => `Не удалось завершить проверку: ${bhTranslate(m[1], 'ru')}`],
  [/^Updated (\d+[dhms]) ago$/, (m) => `Обновлено ${duration(m[1], 'ru')} назад`],
  [/^(\d+[dhms]) ago$/, (m) => `${duration(m[1], 'ru')} назад`],
  [/^~((?:\d+[dhm] ?)+) left$/, (m) => `Осталось примерно ${duration(m[1], 'ru')}`],
  [/^~((?:\d+[dhm] ?)+)$/, (m) => `≈${duration(m[1], 'ru')}`],
  [/^([\d.]+)% a day$/, (m) => `${m[1]}% в день`],
  [/^([\d.]+)% an hour$/, (m) => `${m[1]}% в час`],
  [/^Same as Settings \((\d+)%\)$/, (m) => `Как в настройках (${m[1]}%)`],
  [/^Same as Settings \((\d+) days?\)$/, (m) => `Как в настройках (${m[1]} ${ruPlural(m[1], 'день', 'дня', 'дней')})`],
  [/^Charging, (\d+)%$/, (m) => `Заряжается, ${m[1]}%`],
  [/^(\d+) hidden devices?$/, (m) => `${m[1]} ${ruPlural(m[1], 'скрытое устройство', 'скрытых устройства', 'скрытых устройств')}`],
  [/^(.*) · (\d+) channels?$/, (m) => `${m[1]} · ${m[2]} ${ruPlural(m[2], 'канал', 'канала', 'каналов')}`],
  [/^Version (\S+)$/, (m) => `Версия ${m[1]}`],
  [/^Update available: (v\S+)$/, (m) => `Доступно обновление: ${m[1]}`],
  [/^Update ready: (v\S+)$/, (m) => `Обновление готово: ${m[1]}`],
  [/^Set up (.+)$/, (m) => `Настроить ${m[1]}`],
  [/^(.+): open details$/, (m) => `${m[1]}: открыть сведения`],
  [/^(.+) is at (\d+)%\. Time to charge\.$/, (m) => `Устройство «${m[1]}»: заряд ${m[2]}%. Пора заряжать.`],
  [/^(.+) is charging \((\d+)%\)\.$/, (m) => `Устройство «${m[1]}» заряжается (${m[2]}%).`],
  [/^(.+) is charged \((\d+)%\)\.$/, (m) => `Устройство «${m[1]}» заряжено (${m[2]}%).`],
];

// French: 0 and 1 take the singular.
const frPlural = (n, one, many) => (Number(n) < 2 ? one : many);
function frDiagnosticAgo(text) {
  if (text === 'just now') return 'à l\'instant';
  const m = text.match(/^(\d+) (min|h|days) ago$/);
  if (!m) return text;
  return `il y a ${m[1]} ${m[2] === 'days' ? frPlural(m[1], 'jour', 'jours') : m[2]}`;
}

const FR_PATTERNS = [
  [/^Updated (\d+[dhms]) ago$/, (m) => `Mis à jour il y a ${duration(m[1], 'fr')}`],
  [/^(\d+[dhms]) ago$/, (m) => `il y a ${duration(m[1], 'fr')}`],
  [/^~((?:\d+[dhm] ?)+) left$/, (m) => `Encore ~${duration(m[1], 'fr')}`],
  [/^~((?:\d+[dhm] ?)+)$/, (m) => `~${duration(m[1], 'fr')}`],
  [/^([\d.]+)% a day$/, (m) => `${m[1].replace('.', ',')} % par jour`],
  [/^([\d.]+)% an hour$/, (m) => `${m[1].replace('.', ',')} % par heure`],
  [/^Same as Settings \((\d+)%\)$/, (m) => `Comme dans les paramètres (${m[1]} %)`],
  [/^Same as Settings \((\d+) days?\)$/, (m) => `Comme dans les paramètres (${m[1]} ${frPlural(m[1], 'jour', 'jours')})`],
  [/^Charging, (\d+)%$/, (m) => `En charge, ${m[1]} %`],
  [/^(\d+) hidden devices?$/, (m) => `${m[1]} ${frPlural(m[1], 'appareil masqué', 'appareils masqués')}`],
  [/^(.*) · (\d+) channels?$/, (m) => `${m[1]} · ${m[2]} ${frPlural(m[2], 'canal', 'canaux')}`],
  [/^Version (\S+)$/, (m) => `Version ${m[1]}`],
  [/^Update available: (v\S+)$/, (m) => `Mise à jour disponible : ${m[1]}`],
  [/^Update ready: (v\S+)$/, (m) => `Mise à jour prête : ${m[1]}`],
  [/^Set up (.+)$/, (m) => `Configurer ${m[1]}`],
  [/^(.+): open details$/, (m) => `${m[1]} : ouvrir le détail`],
  // notifications, worded so the device's gender never matters
  [/^(.+) is at (\d+)%\. Time to charge\.$/, (m) => `${m[1]} : ${m[2]} %. Il est temps de le recharger.`],
  [/^(.+) is charging \((\d+)%\)\.$/, (m) => `${m[1]} : en charge (${m[2]} %).`],
  [/^(.+) is charged \((\d+)%\)\.$/, (m) => `${m[1]} : charge terminée (${m[2]} %).`],
  [/^(.+): last reading (\d+) days? ago\. The next one comes when Battery Hub can read it again\.$/, (m) => `${m[1]} : dernier relevé il y a ${m[2]} ${frPlural(m[2], 'jour', 'jours')}. Le prochain arrivera quand Battery Hub pourra de nouveau le lire.`],
  // The check in Settings > Help (diagnostics.js).
  [/^All (\d+) files match what was shipped\.$/, (m) => `Les ${m[1]} fichiers sont identiques à ceux d'origine.`],
  [/^(\d+) of (\d+) files are missing or changed\.$/, (m) => `${m[1]} fichiers sur ${m[2]} sont absents ou modifiés.`],
  [/^You have (\S+), the latest version\.$/, (m) => `Vous avez la ${m[1]}, la dernière version.`],
  [/^You have (\S+)\. The latest is (\S+)\.$/, (m) => `Vous avez la ${m[1]}. La dernière est la ${m[2]}.`],
  [/^You have (\S+)\. Couldn't reach GitHub to compare\.$/, (m) => `Vous avez la ${m[1]}. Impossible de joindre GitHub pour comparer.`],
  [/^Working: found (\d+) devices? in (\d+) ms\.$/, (m) => `Fonctionne : ${m[1]} ${frPlural(m[1], 'appareil trouvé', 'appareils trouvés')} en ${m[2]} ms.`],
  [/^Working: Windows has a battery reading for (\d+) devices?\.$/, (m) => `Fonctionne : Windows a un relevé de batterie pour ${m[1]} ${frPlural(m[1], 'appareil', 'appareils')}.`],
  [/^(\d+) in the last week\.$/, (m) => `${m[1]} au cours de la dernière semaine.`],
  [/^(.+?) The app was ended from outside (\d+) times? \(Windows shutting down, or ended in Task Manager\), which isn't counted\.$/, (m) => `${bhTranslate(m[1], 'fr')} L'application a été fermée de l'extérieur ${m[2]} fois (arrêt de Windows ou Gestionnaire des tâches), ce qui n'est pas compté.`],
  [/^Last read (.+)\.$/, (m) => `Dernier relevé ${frDiagnosticAgo(m[1])}.`],
  [/^Didn't answer, so it may be asleep\. Last read (.+)\.$/, (m) => `Pas de réponse, il est peut-être en veille. Dernier relevé ${frDiagnosticAgo(m[1])}.`],
  [/^Can't read it: (.+)$/, (m) => `Lecture impossible : ${m[1]}`],
  [/^The check couldn't finish: (.+)$/, (m) => `La vérification n'a pas pu se terminer : ${bhTranslate(m[1], 'fr')}`],
  [/^(Opens GitHub with the report filled in|Your browser opened with the report filled in)\. Nothing is posted until you submit it there\. You need a free GitHub account\. Issues are public, so your user name, device serials and Bluetooth details are left out\.( This report is too long for a link, so the full version is also copied for you to paste in\.)?$/, (m) => (m[1].startsWith('Opens') ? 'Ouvre GitHub avec le rapport déjà rempli.' : 'Votre navigateur s\'est ouvert avec le rapport déjà rempli.')
    + ' Rien n\'est publié tant que vous ne l\'envoyez pas là-bas. Un compte GitHub gratuit est nécessaire.'
    + ' Les issues sont publiques : votre nom d\'utilisateur, les numéros de série des appareils et les détails Bluetooth sont retirés.'
    + (m[2] ? ' Ce rapport est trop long pour un lien : la version complète a aussi été copiée pour que vous puissiez la coller.' : '')],
  // The rest of the Help panel (support.js).
  [/^Sent as report #(\d+)\. Replies show up in Settings → Help → Your reports, and you'll get a notification\.$/, (m) => `Envoyé sous le rapport n° ${m[1]}. Les réponses apparaîtront dans Paramètres → Aide → Vos rapports, et vous recevrez une notification.`],
  [/^Sent as report #(\d+)\. The device will be added to the list\.$/, (m) => `Envoyé sous le rapport n° ${m[1]}. L'appareil sera ajouté à la liste.`],
  [/^It couldn't be sent: (.+)$/, (m) => `L'envoi a échoué : ${bhTranslate(m[1], 'fr')}`],
  [/^Your reports couldn't be loaded: (.+)$/, (m) => `Impossible de charger vos rapports : ${bhTranslate(m[1], 'fr')}`],
  [/^Open report #(\d+)$/, (m) => `Ouvrir le rapport n° ${m[1]}`],
  [/^Someone with the same device opened report #(\d+)\. Add yours to it instead of starting a new one\.$/, (m) => `Quelqu'un avec le même appareil a ouvert le rapport n° ${m[1]}. Ajoutez-y le vôtre plutôt que d'en créer un nouveau.`],
  [/^This device was looked at in report #(\d+), which has the answer\. Add yours there if something changed\.$/, (m) => `Cet appareil a été étudié dans le rapport n° ${m[1]}, qui contient la réponse. Ajoutez-y le vôtre si quelque chose a changé.`],
  [/^Battery Hub opened a report on it (.+)\. Add anything new as a comment there\.$/, (m) => `Battery Hub a ouvert un rapport à son sujet ${m[1]}. Ajoutez-y toute nouveauté en commentaire.`],
  [/^(.+) This problem may already be fixed\. Update, then scan again\.$/, (m) => `${bhTranslate(m[1], 'fr')} Ce problème est peut-être déjà corrigé. Mettez à jour, puis relancez l'analyse.`],
  [/^The report couldn't be made: (.+)$/, (m) => `Impossible de créer le rapport : ${bhTranslate(m[1], 'fr')}`],
  [/^The form couldn't be opened: (.+)$/, (m) => `Impossible d'ouvrir le formulaire : ${bhTranslate(m[1], 'fr')}`],
  [/^Opens GitHub with the device filled in, so it can be listed and built in for everyone\. Nothing is posted until you submit it there\. (.+)$/, (m) => `Ouvre GitHub avec l'appareil déjà rempli, pour qu'il soit ajouté à la liste et intégré pour tout le monde. Rien n'est publié tant que vous ne l'envoyez pas là-bas. ${bhTranslate(m[1], 'fr')}`],
  // Set up a device: the scan and the choice of the battery value (app.js)
  [/^The scan takes (\d+) seconds\. While it runs, turn the device off and on once or twice, because many devices only report their battery at power on\. If the device has its own app, keep it open\.$/, (m) => `L'analyse dure ${m[1]} secondes. Pendant ce temps, éteignez et rallumez l'appareil une ou deux fois, car beaucoup d'appareils n'indiquent leur batterie qu'à l'allumage. Si l'appareil a sa propre application, laissez-la ouverte.`],
  [/^Scan failed: (.+)$/, (m) => `L'analyse a échoué : ${bhTranslate(m[1], 'fr')}`],
  [/^Channel 0x([0-9a-fA-F]+), (\w+) report (\d+), seen (\d+) times$/, (m) => `Canal 0x${m[1]}, rapport ${({ input: 'd\'entrée', output: 'de sortie', feature: 'de fonctionnalité' })[m[2]] || m[2]} ${m[3]}, vu ${m[4]} fois`],
  [/^Battery from (\d+)% to (\d+)%, between (\d+)% and (\d+)%\. Use the arrow keys to read each point\.$/, (m) => `Batterie de ${m[1]} % à ${m[2]} %, entre ${m[3]} % et ${m[4]} %. Utilisez les flèches du clavier pour lire chaque point.`],
];

function bhTranslate(text, lang) {
  if (lang === 'en' || text == null) return text;
  const s = String(text);
  const trimmed = s.trim();
  if (!trimmed) return s;
  const table = (typeof BH_STRINGS !== 'undefined' ? BH_STRINGS : require('./i18n-strings').BH_STRINGS)[lang];
  if (!table) return s;
  // Collapse internal whitespace for strings split across multiple source lines.
  const normalized = trimmed.replace(/\s+/g, ' ');
  let out = table[trimmed];
  if (out === undefined && normalized !== trimmed) out = table[normalized];
  if (out === undefined) {
    for (const [re, forms] of PATTERNS) {
      const m = normalized.match(re);
      if (m && forms[lang]) { out = forms[lang](m, lang); break; }
    }
  }
  if (out === undefined && (lang === 'ru' || lang === 'fr')) {
    for (const [re, format] of (lang === 'fr' ? FR_PATTERNS : RU_PATTERNS)) {
      const m = normalized.match(re);
      if (m) { out = format(m); break; }
    }
  }
  if (out === undefined) return s;
  return s.slice(0, s.indexOf(trimmed)) + out + s.slice(s.indexOf(trimmed) + trimmed.length);
}

if (typeof module !== 'undefined' && module.exports) module.exports = { BH_LANGS, PATTERNS, UNITS, resolveLanguage, bhTranslate };
