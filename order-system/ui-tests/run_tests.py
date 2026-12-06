import re, sys, datetime, json
from playwright.sync_api import sync_playwright, expect
BASE='http://127.0.0.1:8099/'
results=[]; problems=[]
def ok(name, cond, extra=''):
    results.append((name, bool(cond), extra))
    print(('PASS' if cond else 'FAIL'), name, extra if not cond else '')
def today(): return datetime.date.today()
def fmtd(d): return d.strftime('%d/%m/%Y')

with sync_playwright() as p:
    b = p.chromium.launch()
    def mk(kind):
        if kind=='mobile':
            return b.new_context(viewport={'width':390,'height':844}, device_scale_factor=2, is_mobile=True, has_touch=True, locale='ar-IQ')
        return b.new_context(viewport={'width':1366,'height':820}, locale='ar-IQ')
    ctx = mk('mobile'); page = ctx.new_page()
    errors=[]
    page.on('console', lambda m: errors.append(m.text) if m.type=='error' else None)
    page.on('pageerror', lambda e: errors.append(str(e)))
    def noscroll(label):
        w = page.evaluate('[document.documentElement.scrollWidth, window.innerWidth]')
        ok(f'no horizontal overflow: {label}', w[0] <= w[1], str(w))

    # ---------- screen 1: login / setup ----------
    page.goto(BASE); page.wait_for_selector('#loginForm')
    ok('first run shows account creation', 'إنشاء حساب' in page.inner_text('h1'))
    page.screenshot(path='shots/m1_setup.png'); noscroll('setup')
    page.click('#loginBtn'); ok('empty login shows error', page.is_visible('#formErr') and 'الرمز' in page.inner_text('#formErr'))
    page.fill('#u','admin'); page.fill('#p','12'); page.fill('#p2','12'); page.click('#loginBtn')
    ok('short password rejected', 'قصيرة' in page.inner_text('#formErr'))
    page.fill('#p','1234'); page.fill('#p2','9999'); page.click('#loginBtn')
    ok('mismatch rejected', 'غير متطابقتين' in page.inner_text('#formErr'))
    page.click('#showPw'); ok('show password toggles', page.get_attribute('#p','type')=='text')
    page.fill('#p2','1234'); page.click('#loginBtn')
    page.wait_for_selector('#newBtn')
    ok('setup logs in and shows orders screen', 'الطلبات' in page.inner_text('h1'))
    ok('token saved on device (localStorage)', page.evaluate("!!localStorage.getItem('orders_token')"))

    # ---------- screen 2: empty orders ----------
    ok('create-order button is above the list', page.evaluate("document.querySelector('#newBtn').getBoundingClientRect().top < document.querySelector('#list').getBoundingClientRect().top"))
    ok('empty state shown', 'لا توجد طلبات' in page.inner_text('#list'))
    page.screenshot(path='shots/m2_orders_empty.png'); noscroll('orders empty')

    # ---------- screen 3: create form ----------
    page.click('#newBtn'); page.wait_for_selector('#f-name')
    t=today()
    ok('registration date defaults to today', page.inner_text('#dt-created .val')==fmtd(t))
    ok('due date defaults to today', page.inner_text('#dt-due .val')==fmtd(t))
    ok('auto chip visible', page.is_visible('#autoChip'))
    hh=page.eval_on_selector_all('#dt-due .hh option','o=>o.map(x=>x.value)')
    mm=page.eval_on_selector_all('#dt-due .mm option','o=>o.map(x=>x.value)')
    ok('24-hour clock (00..23, 00..59)', hh[0]=='00' and hh[-1]=='23' and len(hh)==24 and mm[-1]=='59' and len(mm)==60)
    up=page.locator('#dt-due .arrows button[data-d="1"]'); down=page.locator('#dt-due .arrows button[data-d="-1"]')
    up.click(); ok('up arrow -> next day', page.inner_text('#dt-due .val')==fmtd(t+datetime.timedelta(days=1)))
    up.click(); up.click(); ok('up x3 -> +3 days', page.inner_text('#dt-due .val')==fmtd(t+datetime.timedelta(days=3)))
    down.click(); ok('down arrow -> previous day', page.inner_text('#dt-due .val')==fmtd(t+datetime.timedelta(days=2)))
    page.focus('#dt-due .val'); page.keyboard.press('ArrowUp'); ok('keyboard ArrowUp -> next day', page.inner_text('#dt-due .val')==fmtd(t+datetime.timedelta(days=3)))
    page.keyboard.press('ArrowDown'); page.keyboard.press('ArrowDown'); page.keyboard.press('ArrowDown')
    ok('keyboard ArrowDown x3 back to today', page.inner_text('#dt-due .val')==fmtd(t))
    # month rollover
    page.evaluate("1")  # noop
    for _ in range(40): up.click()
    exp=t+datetime.timedelta(days=40)
    ok('rolls over month/year correctly (+40 days)', page.inner_text('#dt-due .val')==fmtd(exp))
    for _ in range(40): down.click()
    ok('back to today after 40 downs', page.inner_text('#dt-due .val')==fmtd(t))
    # registration date arrows mark it manual
    page.locator('#dt-created .arrows button[data-d="-1"]').click()
    ok('registration date can be moved, auto chip hides', page.inner_text('#dt-created .val')==fmtd(t-datetime.timedelta(days=1)) and not page.is_visible('#autoChip'))
    page.locator('#dt-created .arrows button[data-d="1"]').click()
    page.select_option('#dt-due .hh','21'); page.select_option('#dt-due .mm','39')
    ok('time select works', page.input_value('#dt-due .hh')=='21' and page.input_value('#dt-due .mm')=='39')

    # validation on empty save
    page.click('.form-actions [data-save]')
    ok('empty form shows validation errors', page.locator('.field.bad').count()>=4, str(page.locator('.field.bad').count()))
    ok('error text for name', 'اسم العميل' in page.inner_text('[data-f="name"] .err'))
    page.screenshot(path='shots/m3_form_errors.png')

    # fill
    page.fill('#f-name','أحمد علي')
    page.fill('#f-phone','٠٧٧١٢٣٤٥٦٧٨')
    ok('arabic digits converted in phone', page.input_value('#f-phone')=='07712345678', page.input_value('#f-phone'))
    page.fill('#f-item','قميص أزرق قياس L')
    page.click('[data-q="1"]'); page.click('[data-q="1"]'); ok('qty + button', page.input_value('#f-qty')=='3')
    page.click('[data-q="-1"]'); page.click('[data-q="-1"]'); page.click('[data-q="-1"]'); ok('qty never below 1', page.input_value('#f-qty')=='1')
    page.click('[data-q="1"]'); page.click('[data-q="1"]')  # 3
    page.locator('#f-price').press_sequentially('50000'); ok('price thousands separator', page.input_value('#f-price')=='50,000', page.input_value('#f-price'))
    page.locator('#f-fee').press_sequentially('5000')
    page.locator('#f-paid').press_sequentially('20000')
    ok('final total = price + fee', page.inner_text('#finalTotal')=='55,000')
    ok('remain = total - paid', page.inner_text('#remain')=='35,000')
    page.click('[data-mode="pickup"]')
    ok('pickup disables delivery fee', page.is_disabled('#f-fee') and page.input_value('#f-fee')=='0')
    ok('pickup total excludes fee', page.inner_text('#finalTotal')=='50,000' and page.inner_text('#remain')=='30,000')
    page.click('[data-mode="delivery"]')
    ok('delivery again restores fee/total', page.inner_text('#finalTotal')=='55,000' and not page.is_disabled('#f-fee'))
    # address required for delivery
    page.click('.form-actions [data-save]')
    ok('address required for delivery', 'عنوان' in page.inner_text('[data-f="address"] .err'))
    page.fill('#f-address','بغداد، الكرادة، قرب الجسر، زقاق 5، دار 12')
    page.screenshot(path='shots/m3_form_filled.png', full_page=True); noscroll('form')
    page.click('.form-actions [data-save]')
    page.wait_for_selector('.order')
    ok('order saved and listed', page.locator('.order').count()==1)
    card=page.inner_text('.order')
    ok('card shows name/phone/qty/total/remain', all(s in card for s in ['أحمد علي','07712345678','× 3','55,000','35,000','غير مكتمل','توصيل']), card)

    # more orders
    def add(name, phone, item, qty, price, fee, paid, pickup, addr='', days=0):
        page.click('#newBtn'); page.wait_for_selector('#f-name')
        page.fill('#f-name',name); page.fill('#f-phone',phone); page.fill('#f-item',item)
        page.fill('#f-qty',str(qty)); page.fill('#f-price',str(price)); page.fill('#f-paid',str(paid))
        if pickup: page.click('[data-mode="pickup"]')
        else: page.fill('#f-fee',str(fee)); page.fill('#f-address',addr)
        for _ in range(days): page.locator('#dt-due .arrows button[data-d="1"]').click()
        page.click('.form-actions [data-save]'); page.wait_for_selector('.order')
    add('سارة حسن','07801112233','حقيبة يد',1,25000,0,25000,True)
    add('علي كريم','07901234567','هاتف + غطاء',2,300000,3000,100000,False,'البصرة، حي الجمهورية',days=2)
    ok('3 orders listed', page.locator('.order').count()==3)
    ok('incomplete sorted by nearest due date first', page.locator('.o-name span').nth(1).inner_text() in ('أحمد علي','سارة حسن'))
    ok('pickup order shows pickup tag', 'استلام من المحل' in page.locator('.order', has_text='سارة حسن').inner_text())
    ok('paid-in-full shows مسدد', 'مسدد' in page.locator('.order', has_text='سارة حسن').inner_text())
    page.screenshot(path='shots/m2_orders.png', full_page=True); noscroll('orders list')

    # complete / reopen / filters
    page.locator('.order', has_text='سارة حسن').locator('[data-act="toggle"]').click()
    page.wait_for_selector('.order.done')
    ok('fully paid order completes without prompt', page.locator('.order.done').count()==1 and not page.is_visible('.dialog'))
    page.locator('.order', has_text='أحمد علي').locator('[data-act="toggle"]').click()
    ok('unpaid balance asks confirmation', page.is_visible('.dialog') and '35,000' in page.inner_text('.dialog'))
    page.click('[data-r="0"]'); ok('cancel keeps order open', page.locator('.order.done').count()==1)
    page.locator('.order', has_text='أحمد علي').locator('[data-act="toggle"]').click(); page.click('[data-r="1"]')
    page.wait_for_function("document.querySelectorAll('.order.done').length==2")
    ok('confirm completes order', page.locator('.order.done').count()==2)
    ok('completed sorted after incomplete', 'done' in page.locator('.order').nth(1).get_attribute('class') and 'done' not in page.locator('.order').nth(0).get_attribute('class'))
    page.click('[data-f="open"]'); ok('filter: incomplete', page.locator('.order').count()==1 and 'علي كريم' in page.inner_text('#list'))
    page.click('[data-f="done"]'); ok('filter: complete', page.locator('.order').count()==2)
    page.click('[data-f="all"]'); page.fill('#q','0790'); ok('search by phone', page.locator('.order').count()==1)
    page.fill('#q','قميص'); ok('search by item', page.locator('.order').count()==1 and 'أحمد' in page.inner_text('#list'))
    page.fill('#q','zzzz'); ok('search no result message', 'لا توجد نتائج' in page.inner_text('#list'))
    page.fill('#q','')
    page.locator('.order', has_text='سارة حسن').locator('[data-act="toggle"]').click()
    page.wait_for_function("document.querySelectorAll('.order.done').length==1")
    ok('reopen completed order', page.locator('.order.done').count()==1)

    # edit
    page.locator('.order', has_text='علي كريم').locator('[data-act="edit"]').click(); page.wait_for_selector('#f-name')
    ok('edit form prefilled', page.input_value('#f-name')=='علي كريم' and page.input_value('#f-price')=='300,000' and page.input_value('#f-fee')=='3,000')
    ok('edit keeps saved due date (+2)', page.inner_text('#dt-due .val')==fmtd(t+datetime.timedelta(days=2)))
    page.fill('#f-name','علي كريم الساعدي'); page.fill('#f-paid','303000')
    ok('remain 0 after full payment', page.inner_text('#remain')=='0')
    page.click('.form-actions [data-save]'); page.wait_for_selector('.order')
    ok('edit saved', 'الساعدي' in page.inner_text('#list') and 'مسدد' in page.locator('.order', has_text='الساعدي').inner_text())

    # reload keeps session
    page.reload(); page.wait_for_selector('.order')
    ok('reload keeps login + data', page.locator('.order').count()==3)
    # back button / hash route
    page.goto(BASE+'#new'); page.wait_for_selector('#f-name'); ok('deep link #new works', True)
    page.go_back(); 
    # delete
    page.goto(BASE+'#orders'); page.wait_for_selector('.order')
    page.locator('.order', has_text='سارة حسن').locator('[data-act="del"]').click()
    ok('delete asks confirmation', page.is_visible('.dialog'))
    page.click('[data-r="1"]'); page.wait_for_function("document.querySelectorAll('.order').length==2")
    ok('order deleted', page.locator('.order').count()==2)

    # logout / login
    page.click('#avatarBtn'); ok('account menu opens', page.is_visible('#logoutBtn'))
    page.click('#logoutBtn'); page.wait_for_selector('#loginForm')
    ok('logout shows login (not setup)', 'تسجيل الدخول' in page.inner_text('h1'))
    ok('token removed after logout', page.evaluate("!localStorage.getItem('orders_token')"))
    page.fill('#p','wrong'); page.click('#loginBtn'); page.wait_for_selector('#formErr:not(.hidden)')
    ok('wrong password rejected', 'غير صحيحة' in page.inner_text('#formErr'))
    page.screenshot(path='shots/m1_login.png')
    page.fill('#p','1234'); page.uncheck('#remember'); page.click('#loginBtn'); page.wait_for_selector('.order')
    ok('login ok; remember off -> sessionStorage only', page.evaluate("!localStorage.getItem('orders_token') && !!sessionStorage.getItem('orders_token')"))
    ok('orders still there after re-login', page.locator('.order').count()==2)
    # unauthorized API
    r=page.evaluate("fetch('/api/orders').then(r=>r.status)"); ok('API without token -> 401', r==401, str(r))
    # server-side validation
    r=page.evaluate("""fetch('/api/orders',{method:'POST',headers:{'X-Token':sessionStorage.getItem('orders_token')},body:JSON.stringify({name:'x'})}).then(r=>r.status)""")
    ok('API rejects invalid order -> 400', r==400, str(r))
    ctx.close()

    # ---------- DESKTOP ----------
    ctx = mk('desktop'); page = ctx.new_page()
    page.on('console', lambda m: errors.append('[desktop] '+m.text) if m.type=='error' else None)
    page.on('pageerror', lambda e: errors.append('[desktop] '+str(e)))
    page.goto(BASE); page.wait_for_selector('#loginForm')
    ok('desktop: login screen', 'تسجيل الدخول' in page.inner_text('h1'))
    ok('desktop: two-panel login', page.is_visible('.login-art'))
    page.screenshot(path='shots/d1_login.png')
    page.fill('#u','admin'); page.fill('#p','1234'); page.click('#loginBtn'); page.wait_for_selector('.order')
    ok('desktop: sidebar visible', page.is_visible('.side') and 'كل الطلبات' in page.inner_text('.side'))
    ok('desktop: sidebar is on the right (RTL)', page.evaluate("document.querySelector('.side').getBoundingClientRect().left > window.innerWidth/2"))
    page.screenshot(path='shots/d2_orders.png', full_page=True)
    w=page.evaluate('[document.documentElement.scrollWidth, window.innerWidth]'); ok('desktop: no horizontal overflow (orders)', w[0]<=w[1], str(w))
    page.click('#newBtn'); page.wait_for_selector('#f-name')
    ok('desktop: two columns (payment on the left)', page.evaluate("document.querySelector('.pay-col').getBoundingClientRect().left < document.querySelector('.main-col').getBoundingClientRect().left"))
    ok('desktop: top save button visible', page.locator('.top-actions [data-save]').is_visible())
    page.screenshot(path='shots/d3_form.png', full_page=True)
    w=page.evaluate('[document.documentElement.scrollWidth, window.innerWidth]'); ok('desktop: no horizontal overflow (form)', w[0]<=w[1], str(w))
    page.fill('#f-name','حيدر نوري'); page.fill('#f-phone','07705556677'); page.fill('#f-item','طاولة خشب'); page.fill('#f-address','النجف')
    page.fill('#f-price','120000'); page.fill('#f-fee','7000'); page.fill('#f-paid','50000')
    ok('desktop: totals', page.inner_text('#finalTotal')=='127,000' and page.inner_text('#remain')=='77,000')
    page.locator('.top-actions [data-save]').click(); page.wait_for_selector('.order')
    ok('desktop: save from top button', 'حيدر نوري' in page.inner_text('#list'))
    page.screenshot(path='shots/d2_orders_after.png', full_page=True)
    # desktop small tablet width check
    page.set_viewport_size({'width':820,'height':900}); page.wait_for_timeout(200)
    w=page.evaluate('[document.documentElement.scrollWidth, window.innerWidth]'); ok('tablet 820px: no overflow', w[0]<=w[1], str(w))
    page.set_viewport_size({'width':360,'height':740}); page.wait_for_timeout(200)
    w=page.evaluate('[document.documentElement.scrollWidth, window.innerWidth]'); ok('small phone 360px: no overflow', w[0]<=w[1], str(w))
    ctx.close(); b.close()

print('\nconsole/page errors:', errors if errors else 'none')
fails=[r for r in results if not r[1]]
print(f'\n{len(results)-len(fails)}/{len(results)} checks passed')
sys.exit(1 if fails or errors else 0)
