# Test double that mirrors src/main.rs API (routes, validation, messages) so the real index.html can be tested.
import json, re, secrets, time, hashlib, sys, os
from http.server import ThreadingHTTPServer, BaseHTTPRequestHandler
HTML = open('/mnt/user-data/outputs/order-system/web/index.html','rb').read()
users = {}; sessions = {}; orders = []; next_id = [1]
def valid_dt(s): 
    if not re.fullmatch(r'\d{4}-\d{2}-\d{2} \d{2}:\d{2}', s or ''): return False
    mo,d,h,mi = int(s[5:7]),int(s[8:10]),int(s[11:13]),int(s[14:16])
    return 1<=mo<=12 and 1<=d<=31 and h<=23 and mi<=59
def build(m, oid):
    g = lambda k: (m.get(k) if isinstance(m.get(k), str) else '').strip()
    name,phone,item,address,delivery,ca,da = g('name'),g('phone'),g('item'),g('address'),g('delivery'),g('created_at'),g('due_at')
    if not name: raise ValueError("اسم العميل مطلوب")
    digits = sum(c.isdigit() and c.isascii() for c in phone)
    if digits<10 or digits>15 or len(phone)>20: raise ValueError("رقم الهاتف غير صحيح")
    if not item: raise ValueError("تفاصيل الطلب مطلوبة")
    if delivery not in ('delivery','pickup'): raise ValueError("طريقة الاستلام غير صحيحة")
    if delivery=='delivery' and not address: raise ValueError("العنوان مطلوب عند التوصيل")
    def gi(k, msg):
        v=m.get(k)
        if isinstance(v,bool) or not isinstance(v,(int,float)) or v!=int(v) or abs(v)>=1e12: raise ValueError(msg)
        return int(v)
    qty=gi('qty',"العدد غير صحيح")
    if qty<1 or qty>1000000: raise ValueError("العدد غير صحيح")
    price=gi('price',"سعر الطلب غير صحيح"); paid=gi('paid',"المبلغ الواصل غير صحيح"); fee=gi('fee',"أجور التوصيل غير صحيحة")
    if min(price,paid,fee)<0: raise ValueError("المبلغ غير صحيح")
    if delivery=='pickup': fee=0
    if not valid_dt(ca) or not valid_dt(da): raise ValueError("التاريخ أو الوقت غير صحيح")
    return dict(id=oid,name=name,phone=phone,item=item,qty=qty,address=address,delivery=delivery,price=price,fee=fee,paid=paid,created_at=ca,due_at=da,done=m.get('done') is True)
class H(BaseHTTPRequestHandler):
    def log_message(self,*a): pass
    def send(self, code, body, ctype='application/json; charset=utf-8'):
        if isinstance(body,(dict,list)): body=json.dumps(body,ensure_ascii=False).encode()
        self.send_response(code); self.send_header('Content-Type',ctype); self.send_header('Content-Length',str(len(body))); self.send_header('Cache-Control','no-store'); self.end_headers(); self.wfile.write(body)
    def err(self,code,msg): self.send(code,{"error":msg})
    def body(self):
        n=int(self.headers.get('Content-Length') or 0)
        try: return json.loads(self.rfile.read(n) or b'{}')
        except Exception: return None
    def do_GET(self): self.route('GET')
    def do_POST(self): self.route('POST')
    def do_PUT(self): self.route('PUT')
    def do_DELETE(self): self.route('DELETE')
    def route(self, method):
        path=self.path.split('?')[0]
        if method=='GET' and path in ('/','/index.html'): return self.send(200,HTML,'text/html; charset=utf-8')
        if method=='GET' and path=='/favicon.ico': return self.send(204,b'','image/x-icon')
        if not path.startswith('/api/'): return self.err(404,"الصفحة غير موجودة")
        if method=='GET' and path=='/api/status': return self.send(200,{"has_user":len(users)>0})
        if method=='POST' and path in ('/api/setup','/api/login'):
            m=self.body()
            if m is None: return self.err(400,"طلب غير صالح")
            u=(m.get('username') or '').strip() if isinstance(m.get('username'),str) else ''; p=m.get('password') if isinstance(m.get('password'),str) else ''
            if path=='/api/setup':
                if users: return self.err(403,"الحساب موجود مسبقاً")
                if not 2<=len(u)<=32: return self.err(400,"الرمز يجب أن يكون بين 2 و 32 حرفاً")
                if len(p)<4: return self.err(400,"كلمة المرور قصيرة (4 أحرف على الأقل)")
                users[u]=hashlib.sha256(p.encode()).hexdigest()
            else:
                if users.get(u)!=hashlib.sha256(p.encode()).hexdigest():
                    time.sleep(0.6); return self.err(401,"الرمز أو كلمة المرور غير صحيحة")
            t=secrets.token_hex(24); sessions[t]=u; return self.send(200,{"token":t,"username":u})
        tok=self.headers.get('X-Token','')
        if not tok or tok not in sessions: return self.err(401,"غير مصرح، سجّل الدخول")
        if method=='POST' and path=='/api/logout': sessions.pop(tok,None); return self.send(200,{"ok":True})
        if path=='/api/orders' and method=='GET': return self.send(200,orders)
        if path=='/api/orders' and method=='POST':
            m=self.body()
            if m is None: return self.err(400,"طلب غير صالح")
            try: o=build(m,next_id[0])
            except ValueError as e: return self.err(400,str(e))
            next_id[0]+=1; orders.append(o); return self.send(201,o)
        mm=re.fullmatch(r'/api/orders/(\d+)',path)
        if mm:
            oid=int(mm.group(1))
            if method=='PUT':
                m=self.body()
                if m is None: return self.err(400,"طلب غير صالح")
                try: o=build(m,oid)
                except ValueError as e: return self.err(400,str(e))
                for i,x in enumerate(orders):
                    if x['id']==oid: orders[i]=o; return self.send(200,o)
                return self.err(404,"الطلب غير موجود")
            if method=='DELETE':
                n=len(orders); orders[:]=[x for x in orders if x['id']!=oid]
                return self.send(200,{"ok":True}) if len(orders)!=n else self.err(404,"الطلب غير موجود")
        return self.err(404,"غير موجود")
ThreadingHTTPServer(('127.0.0.1',int(sys.argv[1])),H).serve_forever()
