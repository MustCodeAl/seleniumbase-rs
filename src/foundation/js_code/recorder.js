// Recorder Mode page script.
//
// A port of `recorder_js` from SeleniumBase 4.56.2
// (seleniumbase/js_code/recorder_js.py, MIT licence, Michael Mintz), kept
// as it is except for the blocks marked SBRS (it records the top frame only; a
// CAPTCHA frame is one 'captcha' action; a blank frame is not opened). One is
// in `saveRecordedActions`: an
// `input` action typed into a password field gets a fifth element, 'secret'.
//
// It stores `[kind, a, b, Date.now()]` actions in `document.recorded_actions`
// and mirrors them to sessionStorage `recorded_actions`.
// SBRS: the script records the top frame only, as Python's Recorder does (its
// extension has no `all_frames`, and `activate_recorder` runs the script in the
// top document). Page.addScriptToEvaluateOnNewDocument runs it in every frame
// too, and a frame of the same origin shares the top frame's sessionStorage:
// its load would be written down as a page to open and its clicks as steps.
// What a person does in a frame is seen from the top frame, by the 'blur'
// handler below. The top-frame and run-once guards plus `sbClickTarget` and
// `sbBestSelector` (`best_selector.js`) are prepended by `RECORDER_JS`.

var ssOccurrences = function(string, subString, allowOverlapping) {
    if (subString.length <= 0)
        return (string.length + 1);
    var n = 0;
    var pos = 0;
    var step = allowOverlapping ? 1 : subString.length;
    while (true) {
        pos = string.indexOf(subString, pos);
        if (pos >= 0) { ++n; pos += step; }
        else break;
    }
    return n;
};
function tagName(el) {
    return el.tagName.toLowerCase();
};
// SBRS: which CAPTCHA widget a frame holds ('' for any other frame). The
// widgets are cross-site frames the recorder cannot see into, and a person
// who answers one is not writing a test step.
function sbCaptchaProvider(el) {
    var src = '', title = '';
    try {
        src = (el.getAttribute('src') || '').toLowerCase();
        title = (el.getAttribute('title') || '').toLowerCase();
    } catch (sberr) { return ''; }
    if (/\/recaptcha\//.test(src) || src.includes('recaptcha.net') ||
        title.includes('recaptcha')) return 'recaptcha';
    if (src.includes('hcaptcha.com') || title.includes('hcaptcha') ||
        el.hasAttribute('data-hcaptcha-widget-id')) return 'hcaptcha';
    if (src.includes('challenges.cloudflare.com') ||
        title.includes('cloudflare security challenge')) return 'turnstile';
    if (src.includes('captcha-delivery.com')) return 'datadome';
    return '';
};
// SBRS: a frame whose address is not a page: `about:blank`, `about:srcdoc`.
function sbBlankSrc(src) {
    return /^\s*(about:|javascript:)/i.test(src);
};
// SBRS: delegate selector generation to shared `sbBestSelector` (`best_selector.js`).
var getBestSelector = sbBestSelector;
var turnIntoParentAsNeeded = sbClickTarget;

function useHref(tag_name, el) {
    return (tag_name === 'a' && el.hasAttribute('href') &&
            el.getAttribute('href').length > 0 && el.origin != 'null');
};
function saveRecordedActions() {
    // SBRS: a text typed into a password field carries a fifth element,
    // 'secret', so that the generators never write the password down.
    for (var sbi = 0; sbi < document.recorded_actions.length; sbi++) {
        var sba = document.recorded_actions[sbi];
        if (sba[0] === 'input' && sba.length === 4) {
            try {
                var sbe = document.querySelector(sba[1]);
                if (sbe && sbe.type === 'password') sba.push('secret');
            } catch (sberr) {}
        }
    }
    json_rec_act = JSON.stringify(document.recorded_actions);
    sessionStorage.setItem('recorded_actions', json_rec_act);
};
function new_tab_on_new_origin() {
    var AllAnchorTags = document.getElementsByTagName('a');
    for (var i = 0; i < AllAnchorTags.length; i++) {
        if (!AllAnchorTags[i].sbset) {
            AllAnchorTags[i].sbset = true;
            AllAnchorTags[i].addEventListener('click', function (event) {
                rec_mode = sessionStorage.getItem('recorder_mode');
                if (rec_mode !== '2' && rec_mode !== '3') {
                    if (this.origin &&
                        this.origin != 'null' &&
                        this.origin != document.location.origin &&
                        this.hasAttribute('href'))
                    {
                        event.preventDefault();
                        window.open(this.href, '_blank').focus();
                    }
                } else { event.preventDefault(); event.stopPropagation(); }
            }, false);
        }
    }
};
new_tab_on_new_origin();
var AllInputTags = document.getElementsByTagName('input');
var AllButtonTags = document.getElementsByTagName('button');
var All_IB_Tags = [];
All_IB_Tags.push(...AllInputTags, ...AllButtonTags);
for (var i = 0; i < All_IB_Tags.length; i++) {
    All_IB_Tags[i].addEventListener('click', function (event) {
        rec_mode = sessionStorage.getItem('recorder_mode');
        if (rec_mode === '2' || rec_mode === '3')
        { event.preventDefault(); event.stopPropagation(); }
    }, false);
}
var SearchInputs = document.querySelectorAll('input[type="search"]');
for (var i = 0; i < SearchInputs.length; i++) {
    SearchInputs[i].addEventListener('change', function (event) {
        new_tab_on_new_origin();
    }, false);
}
var AwayForms = document.querySelectorAll('form[action^="//"]');
for (var i = 0; i < AwayForms.length; i++) {
    AwayForms[i].target = '_blank';
}
var reset_recorder_state = function() {
    document.recorded_actions = [];
    sessionStorage.setItem('pause_recorder', 'no');
    sessionStorage.setItem('recorder_mode', '1');
    sessionStorage.setItem('recorder_title', document.title);
    const d_now = Date.now();
    document.recorder_last_mouseup = d_now;
    w_orig = window.location.origin;
    w_href = window.location.href;
    if (sessionStorage.getItem('recorder_activated') === 'yes') {
        ss_ra = JSON.parse(sessionStorage.getItem('recorded_actions'));
        document.recorded_actions = ss_ra;
        document.recorded_actions.push(['_url_', w_orig, w_href, d_now]);
    }
    else {
        sessionStorage.setItem('recorder_activated', 'yes');
        document.recorded_actions.push(['begin', w_orig, w_href, d_now]);
    }
    saveRecordedActions();
    return;
};
reset_recorder_state();
var __sbLastRecordedHref = window.location.href;
var __sbCheckUrlChange = function () {
    if (window.location.href !== __sbLastRecordedHref) {
        __sbLastRecordedHref = window.location.href;
        var d_now = Date.now();
        var w_orig = window.location.origin;
        var w_href = window.location.href;
        if (!document.recorded_actions) {
            document.recorded_actions = [];
        }
        document.recorded_actions.push(['_url_', w_orig, w_href, d_now]);
        saveRecordedActions();
        new_tab_on_new_origin();
    }
};
window.addEventListener('popstate', __sbCheckUrlChange, false);
window.addEventListener('hashchange', __sbCheckUrlChange, false);
if (typeof history !== 'undefined' && history.pushState && !history.__sbPushHooked) {
    history.__sbPushHooked = true;
    var __origPushState = history.pushState;
    history.pushState = function () {
        var ret = __origPushState.apply(this, arguments);
        __sbCheckUrlChange();
        return ret;
    };
    var __origReplaceState = history.replaceState;
    history.replaceState = function () {
        var ret = __origReplaceState.apply(this, arguments);
        __sbCheckUrlChange();
        return ret;
    };
}
var reset_if_recorder_undefined = function() {
    if (typeof document.recorded_actions === 'undefined')
        reset_recorder_state();
};
var set_border = function(color) {
    document.querySelector('body').style.border = '5px solid ' + color;
    document.querySelector('body').style.borderRadius = '10px';
};

document.body.addEventListener('mouseover', function (event) {
    reset_if_recorder_undefined();
    if (sessionStorage.getItem('pause_recorder') === 'yes') return;
    const el = event.target;
    const selector = getBestSelector(el);
    if (!selector.startsWith('body') && !selector.includes(' div')) {
        document.title = selector;
    }
});
document.body.addEventListener('mouseout', function (event) {
    reset_if_recorder_undefined();
    if (sessionStorage.getItem('pause_recorder') === 'yes') return;
    document.title = sessionStorage.getItem('recorder_title');
});
window.addEventListener('blur', () => {
    setTimeout(() => {
    reset_if_recorder_undefined();
    rec_mode = sessionStorage.getItem('recorder_mode');
    if (rec_mode === '2' || rec_mode === '3') return;
    const el = document.activeElement;
    const d_now = Date.now();
    const d_now2 = d_now + 1;
    const doc_t = document.title;
    // SBRS: a CAPTCHA widget is not recorded, switched to or opened in a tab
    // of its own. One 'captcha' action says it was used (the generators write
    // a comment for it), once for each run of them.
    if (tagName(el) === 'iframe' &&
        sessionStorage.getItem('pause_recorder') !== 'yes')
    {
        const provider = sbCaptchaProvider(el);
        if (provider) {
            const ra_n = document.recorded_actions.length;
            if (ra_n === 0 ||
                document.recorded_actions[ra_n-1][0] !== 'captcha' ||
                document.recorded_actions[ra_n-1][1] !== provider)
            {
                document.recorded_actions.push(
                    ['captcha', provider, window.location.origin, d_now]);
                saveRecordedActions();
            }
            return;
        }
    }

    skip_open = false;
    if (tagName(el) === 'iframe' &&
        doc_t.startsWith('iframe') &&
        Date.now() - document.recorder_last_mouseup > 32)
    {
        const selector = getBestSelector(el);
        const el_cw = el.contentWindow;
        origin = window.location.origin;
        if (el.hasAttribute('src') && el.getAttribute('src').length > 0 &&
            !sbBlankSrc(el.getAttribute('src'))) {
            if (el.src.startsWith('data:')) return;
            skip_open = true;
            window.__sbRecorderFrameSeq = (window.__sbRecorderFrameSeq || 0) + 1;
            window.open(el.src, "__sb_recorder_frame_" + d_now + "_" + window.__sbRecorderFrameSeq);
        }
        else {
            // SBRS: a frame with no address (inline, about:blank) shows its
            // content in this document; one that is empty or that this page
            // cannot read has nothing to record, and is not a step.
            try {
                if (!el_cw.document.body ||
                    el_cw.document.body.innerHTML.trim().length === 0) return;
                document.body.innerHTML = el_cw.document.body.innerHTML;
            } catch (sberr) { return; }
        }
        window.focus();
        document.recorded_actions.push(['sw_fr', selector, origin, d_now]);
        if (skip_open)
            document.recorded_actions.push(['sk_fo', '', origin, d_now2]);
        saveRecordedActions();
    }
    });
}, { once: false });
document.body.addEventListener('click', function (event) {
    // do nothing
});
document.body.addEventListener('dblclick', function (event) {
    reset_if_recorder_undefined();
    if (sessionStorage.getItem('pause_recorder') === 'yes') return;
    document.recorded_actions.push(['dbclk', '', '', Date.now()+1]);
    saveRecordedActions();
});
document.body.addEventListener('submit', function (event) {
    reset_if_recorder_undefined();
    if (sessionStorage.getItem('pause_recorder') === 'yes') return;
    const d_now = Date.now();
    ra_len = document.recorded_actions.length;
    if (ra_len > 0 &&
        document.recorded_actions[ra_len-1][0] === 'input' &&
        !document.recorded_actions[ra_len-1][2].endsWith('\n'))
    {
        selector = document.recorded_actions[ra_len-1][1];
        text = document.recorded_actions[ra_len-1][2] + '\n';
        document.recorded_actions.pop();
        document.recorded_actions.push(['input', selector, text, d_now]);
        saveRecordedActions();
    }
});
document.body.addEventListener('formdata', function (event) {
    reset_if_recorder_undefined();
    if (sessionStorage.getItem('pause_recorder') === 'yes') return;
    const d_now = Date.now();
    ra_len = document.recorded_actions.length;
    if (ra_len > 0 &&
        document.recorded_actions[ra_len-1][0] === 'input' &&
        !document.recorded_actions[ra_len-1][2].endsWith('\n'))
    {
        selector = document.recorded_actions[ra_len-1][1];
        text = document.querySelector(selector).value + '\n';
        document.recorded_actions.pop();
        document.recorded_actions.push(['input', selector, text, d_now]);
        saveRecordedActions();
    }
});
document.body.addEventListener('dragstart', function (event) {
    reset_if_recorder_undefined();
    if (sessionStorage.getItem('pause_recorder') === 'yes') return;
    const d_now = Date.now();
    const el = event.target;
    const selector = getBestSelector(el);
    ra_len = document.recorded_actions.length;
    rec_mode = sessionStorage.getItem('recorder_mode');
    if (rec_mode === '2' || rec_mode === '3') return;
    if (ra_len > 0 &&
        document.recorded_actions[ra_len-1][0] === 'mo_dn' &&
        document.recorded_actions[ra_len-1][1] === selector)
    {
        document.recorded_actions.pop();
    }
    if (el.draggable === true) {
        document.recorded_actions.push(['drags', selector, '', d_now]);
    }
    saveRecordedActions();
});
document.body.addEventListener('dragend', function (event) {
    reset_if_recorder_undefined();
    if (sessionStorage.getItem('pause_recorder') === 'yes') return;
    ra_len = document.recorded_actions.length;
    if (ra_len > 0 && document.recorded_actions[ra_len-1][0] === 'drags')
    {
        document.recorded_actions.pop();
        saveRecordedActions();
    }
});
document.body.addEventListener('drop', function (event) {
    reset_if_recorder_undefined();
    if (sessionStorage.getItem('pause_recorder') === 'yes') return;
    const d_now = Date.now();
    const el = event.target;
    const selector = getBestSelector(el);
    ra_len = document.recorded_actions.length;
    if (ra_len > 0 && document.recorded_actions[ra_len-1][0] === 'drags')
    {
        drg_s = document.recorded_actions[ra_len-1][1];
        document.recorded_actions.pop();
        document.recorded_actions.push(['ddrop', drg_s, selector, d_now]);
        saveRecordedActions();
    }
});
document.body.addEventListener('change', function (event) {
    reset_if_recorder_undefined();
    if (sessionStorage.getItem('pause_recorder') === 'yes') return;
    const d_now = Date.now();
    const el = event.target;
    const selector = getBestSelector(el);
    ra_len = document.recorded_actions.length;
    tag_name = tagName(el);
    e_type = el.type;
    if (tag_name === 'select')
    {
        el_computed = document.querySelector(selector);
        optxt = el_computed.options[el_computed.selectedIndex].text;
        document.recorded_actions.push(['s_opt', selector, optxt, d_now]);
    }
    else if (tag_name === 'input' && e_type === 'range')
    {
        if (ra_len > 0 && document.recorded_actions[ra_len-1][1] === selector)
        {
            document.recorded_actions.pop();
            ra_len = document.recorded_actions.length;
        }
        if (ra_len > 0 && document.recorded_actions[ra_len-1][1] === selector)
        {
            document.recorded_actions.pop();
            ra_len = document.recorded_actions.length;
        }
        value = el.value;
        document.recorded_actions.push(['set_v', selector, value, d_now]);
    }
    else if (tag_name === 'input' && e_type === 'file') {
        if (ra_len > 0 && document.recorded_actions[ra_len-1][1] === selector)
        {
            document.recorded_actions.pop();
            ra_len = document.recorded_actions.length;
        }
        value = el.value;
        document.recorded_actions.push(['cho_f', selector, value, d_now]);
    }
    else if (ra_len > 0 &&
        document.recorded_actions[ra_len-1][1] === selector &&
        tag_name === 'input' && e_type === 'checkbox')
    {
        document.recorded_actions.pop();
        ra_len = document.recorded_actions.length;
        if (ra_len > 0 && document.recorded_actions[ra_len-1][1] === selector)
            document.recorded_actions.pop();
    }
    if (tag_name === 'input' && e_type === 'checkbox' && el.checked)
        document.recorded_actions.push(['c_box', selector, 'yes', d_now]);
    else if (tag_name === 'input' && e_type === 'checkbox' && !el.checked)
        document.recorded_actions.push(['c_box', selector, 'no', d_now]);
    saveRecordedActions();
});
document.body.addEventListener('mousedown', function (event) {
    reset_if_recorder_undefined();
    new_tab_on_new_origin();
    if (sessionStorage.getItem('pause_recorder') === 'yes') return;
    const d_now = Date.now();
    el = event.target;
    const selector = getBestSelector(el);
    ra_len = document.recorded_actions.length;
    rec_mode = sessionStorage.getItem('recorder_mode');
    tag_name = tagName(el);
    if (rec_mode === '2' || rec_mode === '3')
    {
        el = turnIntoParentAsNeeded(el);
        text = el.innerText;
        t_con = el.textContent;
        origin = window.location.origin;
        sel_has_contains = selector.includes(':contains(');
        if (!text) { text = ''; }
        text = text.trim();
        if (el.tagName.toLowerCase() == "input")
            text = el.value.trim();
        if (!t_con) { t_con = ''; }
        if (rec_mode === '2' || (
            rec_mode === '3' && sel_has_contains && text === t_con.trim()))
        {
            document.recorded_actions.push(['as_el', selector, origin, d_now]);
            saveRecordedActions();
            return;
        }
        else if (rec_mode === '3') {
            action = 'as_et';
            var match = /\r|\n/.exec(text);
            if (match) {
                lines = text.split(/\r\n|\r|\n/g);
                text = '';
                for (var i = 0; i < lines.length; i++) {
                    if (lines[i].length > 0) {
                        action = 'as_te'; text = lines[i]; break;
                    }
                }
            }
            tex_sel = [text, selector];
            document.recorded_actions.push([action, tex_sel, origin, d_now]);
            saveRecordedActions();
            return;
        }
    }
    if (ra_len > 0 && document.recorded_actions[ra_len-1][0] === 'mo_dn')
        document.recorded_actions.pop();
    if (tag_name === 'select') {
        // do nothing ('change' action)
    }
    else
        document.recorded_actions.push(['mo_dn', selector, '', d_now]);
    saveRecordedActions();
});
document.body.addEventListener('mouseup', function (event) {
    reset_if_recorder_undefined();
    if (sessionStorage.getItem('pause_recorder') === 'yes') return;
    const d_now = Date.now();
    document.recorder_last_mouseup = d_now;
    const el = event.target;
    selector = getBestSelector(el);
    ra_len = document.recorded_actions.length;
    tag_name = tagName(el);
    parent_el = el.parentElement;
    parent_tag_name = tagName(parent_el);
    grand_el = "";
    grand_tag_name = "";
    origin = "";
    rec_mode = sessionStorage.getItem('recorder_mode');
    if (rec_mode === '2' || rec_mode === '3') return;
    if (parent_el.parentElement != null) {
        grand_el = parent_el.parentElement; grand_tag_name = tagName(grand_el);
    }
    if (ra_len > 0 &&
        document.recorded_actions[ra_len-1][1] === selector &&
        (document.recorded_actions[ra_len-1][0] === 'mo_dn' ||
         tag_name === 'a' || parent_tag_name === 'a') && tag_name !== 'select')
    {
        href = '';
        if (useHref(tag_name, el))
        {
            href = el.href; origin = el.origin;
        }
        else if (useHref(parent_tag_name, parent_el))
        {
            href = parent_el.href; origin = parent_el.origin;
        }
        else if (useHref(grand_tag_name, grand_el))
        {
            href = grand_el.href; origin = grand_el.origin;
        }
        document.recorded_actions.pop();
        child_count = ssOccurrences(selector, ' > ');
        if ((tag_name === "a" && !el.hasAttribute('onclick') &&
             child_count > 0 && href.length > 0) ||
            (parent_tag_name === "a" && href.length > 0 &&
             child_count > 1 && !parent_el.hasAttribute('onclick')) ||
            (grand_tag_name === "a" && href.length > 0 &&
             child_count > 2 && !grand_el.hasAttribute('onclick')))
        {
            w_orig = window.location.origin;
            if (origin === w_orig)
                document.recorded_actions.push(['_url_', origin, href, d_now]);
            else
                document.recorded_actions.push(['begin', origin, href, d_now]);
        }
        else
            document.recorded_actions.push(['click', selector, href, d_now]);
        // hover+click
        if (el.parentElement.classList.contains('dropdown-content') &&
            el.parentElement.parentElement.classList.contains('dropdown'))
        {
            ch_s = selector;
            pa_el = el.parentElement.parentElement;
            pa_s = getBestSelector(pa_el);
            if (pa_el.childElementCount >= 2 &&
               !pa_el.firstElementChild.classList.contains('dropdown-content'))
            {
                pa_el = pa_el.firstElementChild;
                pa_s = getBestSelector(pa_el);
            }
            document.recorded_actions.pop();
            document.recorded_actions.push(['h_clk', pa_s, ch_s, d_now]);
        }
        else if (tag_name === 'canvas')
        {
            rect = el.getBoundingClientRect();
            p_x = event.clientX - rect.left;
            p_y = event.clientY - rect.top;
            c_offset = [selector, p_x, p_y];
            document.recorded_actions.pop();
            document.recorded_actions.push(['canva', c_offset, href, d_now]);
        }
    }
    else if (ra_len > 0 &&
        document.recorded_actions[ra_len-1][0] === 'mo_dn' &&
        document.recorded_actions[ra_len-1][1] === selector &&
        tag_name === 'select')
    { document.recorded_actions.pop(); }
    else if (ra_len > 0 &&
        document.recorded_actions[ra_len-1][0] === 'mo_dn')
    {
        // accidental drag&drop
        document.recorded_actions.pop();
    }
    saveRecordedActions();
});
document.body.addEventListener('contextmenu', function (event) {
    reset_if_recorder_undefined();
    if (sessionStorage.getItem('pause_recorder') === 'yes') return;
    const el = event.target;
    const selector = getBestSelector(el);
    ra_len = document.recorded_actions.length;
    if (ra_len > 0 &&
        document.recorded_actions[ra_len-1][0] === 'mo_dn' &&
        document.recorded_actions[ra_len-1][1] === selector)
    {
        document.recorded_actions.pop();
        saveRecordedActions();
    }
});
document.body.addEventListener('keydown', function (event) {
    reset_if_recorder_undefined();
    if (sessionStorage.getItem('pause_recorder') === 'yes') return;
    if (document.recorded_actions.length == 0) return;
    const el = event.target;
    const selector = getBestSelector(el);
    const d_now = Date.now();
    const tag_name = tagName(el);
    const l_key = event.key.toLowerCase();
    if (l_key === 'enter' && (tag_name === 'button' || tag_name === 'a'))
    {
        href = '';
        if (useHref(tag_name, el))
            href = el.href;
        document.recorded_actions.push(['click', selector, href, d_now]);
        saveRecordedActions();
    }
});
document.body.addEventListener('keyup', function (event) {
    reset_if_recorder_undefined();
    // pause+resume controls
    pause_rec = sessionStorage.getItem('pause_recorder');
    rec_mode = sessionStorage.getItem('recorder_mode');
    l_key = event.key.toLowerCase();
    no_border = 'none';
    if (l_key === 'escape' && pause_rec === 'no' && rec_mode === '1') {
        sessionStorage.setItem('pause_recorder', 'yes');
        pause_rec = 'yes';
        console.log('SeleniumBase Recorder paused');
        document.querySelector('body').style.border = no_border;
        document.title = sessionStorage.getItem('recorder_title');
    }
    else if ((event.key === '`' || event.key === '~') && pause_rec === 'yes') {
        sessionStorage.setItem('pause_recorder', 'no');
        pause_rec = 'no';
        console.log('SeleniumBase Recorder resumed');
        set_border('#F43344');
    }
    else if (event.key === '^' && pause_rec === 'no') {
        sessionStorage.setItem('recorder_mode', '2');
        set_border('#EF5BE9');
    }
    else if (event.key === '&' && pause_rec === 'no') {
        sessionStorage.setItem('recorder_mode', '3');
        set_border('#30C6C6');
    }
    else if (pause_rec === 'no' && l_key !== 'shift' && l_key !== 'backspace')
    {
        sessionStorage.setItem('recorder_mode', '1');
        set_border('#F43344');
    }
    // after switching modes
    if (sessionStorage.getItem('pause_recorder') === 'yes') return;
    const d_now = Date.now();
    const el = event.target;
    const selector = getBestSelector(el);
    skip_input = false;
    if ((tagName(el) === 'input' &&
        el.type !== 'checkbox' &&
        el.type !== 'range') ||
        tagName(el) === 'textarea')
    {
        ra_len = document.recorded_actions.length;
        if (ra_len > 0 && l_key === 'enter' &&
            document.recorded_actions[ra_len-1][0] === 'input' &&
            document.recorded_actions[ra_len-1][1] === selector &&
            !document.recorded_actions[ra_len-1][2].endsWith('\n'))
        {
            s_text = document.recorded_actions[ra_len-1][2] + '\n';
            document.recorded_actions.pop();
            document.recorded_actions.push(['input', selector, s_text, d_now]);
            document.recorded_actions.push(['submi', selector, s_text, d_now]);
            skip_input = true;
        }
        else if (ra_len > 0 &&
            document.recorded_actions[ra_len-1][0] === 'click' &&
            document.recorded_actions[ra_len-1][1] === selector)
        {
            document.recorded_actions.pop();
        }
        else if (ra_len > 0 &&
            document.recorded_actions[ra_len-1][0] === 'input' &&
            document.recorded_actions[ra_len-1][1] === selector &&
            !document.recorded_actions[ra_len-1][2].endsWith('\n') &&
            l_key !== 'tab')
        {
            document.recorded_actions.pop();
        }
        else if (ra_len > 0 &&
            document.recorded_actions[ra_len-1][0] === 'input' &&
            document.recorded_actions[ra_len-1][1] === selector &&
            document.recorded_actions[ra_len-1][2].endsWith('\n'))
        {
            skip_input = true;
        }
        if (!skip_input && !el.hasAttribute('readonly') && l_key !== 'tab') {
            document.recorded_actions.push(
                ['input', selector, el.value, d_now]);
        }
    }
    saveRecordedActions();
});
set_border('#F43344');
