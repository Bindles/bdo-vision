/* Execute the actual shipped CP page in a small DOM fixture. No browser driver. */
'use strict';
const assert=require('assert'),fs=require('fs'),vm=require('vm');
const nodes=new Map(),timers=[];let exported=null;
class TestBlob{constructor(parts){this.text=parts.join('');}}
class Element{
 setAttribute(key,value){this[key]=value;}
 constructor(){this.dataset={};this.style={};this.listeners={};this.value='';this.classList={add(){},toggle(){}};this.parentNode={setAttribute(){}};}
 set innerHTML(value){this.html=value;for(const match of value.matchAll(/id="([^"]+)"/g))if(!nodes.has(match[1]))nodes.set(match[1],new Element());}
 get innerHTML(){return this.html||'';}
 appendChild(){} addEventListener(type,fn){this.listeners[type]=fn;} click(){} remove(){}
 querySelector(selector){return this.querySelectorAll(selector)[0]||new Element();}
 querySelectorAll(selector){if(!this.inputs)this.inputs=[...this.innerHTML.matchAll(/data-(cp|stock)="([^"]+)"[^>]*value="([^"]*)"/g)].map(m=>{const n=new Element();n.dataset[m[1]]=m[2];n.value=m[3];return n;});return this.inputs.filter(n=>selector==='[data-cp]'?n.dataset.cp:selector==='[data-stock]'?n.dataset.stock:selector==='[data-cp=cashPolicy]'?n.dataset.cp==='cashPolicy':false);}
}
for(const id of ['sidebarNav','viewCraft'])nodes.set(id,new Element());nodes.get('viewCraft').parentNode=new Element();
const storage=new Map(),context={console,structuredClone,Blob:TestBlob,URL:{createObjectURL:blob=>{exported=blob;return 'blob:test';},revokeObjectURL(){}},URLSearchParams,AbortSignal,MouseEvent:class{},localStorage:{getItem:k=>storage.get(k)||null,setItem:(k,v)=>storage.set(k,v)},location:{protocol:'file:',hostname:'',hash:'#cp'},history:{replaceState(){}},showView(){},document:{getElementById:id=>nodes.get(id),createElement:()=>new Element(),body:{appendChild(){}},querySelectorAll:()=>[]},setTimeout:fn=>{timers.push(fn);return timers.length;},clearTimeout(){},addEventListener(){}};context.window=context;
vm.createContext(context);
const html=fs.readFileSync('bdo-market-intelligence.html','utf8'),block=html.split('<!-- VISION CP START -->')[1].split('<!-- VISION CP END -->')[0],script=block.match(/<script>([\s\S]*)<\/script>/)[1];
vm.runInContext(script,context);
const host=nodes.get('visionCP'),output=nodes.get('cpOutput');assert(output.innerHTML.includes('567 CP'));assert(output.innerHTML.includes('Market prices needed'));
const targetOutput=nodes.get('cpTargetOutput');assert(targetOutput.innerHTML.includes('Reach my target CP'));assert(targetOutput.innerHTML.includes('Combine byproducts'));assert(targetOutput.innerHTML.includes('Additional needed'));assert(targetOutput.innerHTML.includes('Owned EXP allocation'));assert.equal(targetOutput.hidden,true);nodes.get('cpTargetTab').onclick();assert.equal(output.hidden,true);assert.equal(targetOutput.hidden,false);nodes.get('cpOverviewTab').onclick();assert.equal(output.hidden,false);assert(!output.innerHTML.includes('Reach my target CP'));
assert.equal(nodes.get('cpOverviewTab')['aria-selected'],'true');
nodes.get('cpTargetTab').focus=()=>{};nodes.get('cpOverviewTab').focus=()=>{};
nodes.get('cpTabs').onkeydown({key:'End',preventDefault(){}});
assert.equal(nodes.get('cpTargetTab')['aria-selected'],'true');
assert.equal(nodes.get('cpOverviewTab').tabIndex,-1);
nodes.get('cpTabs').onkeydown({key:'Home',preventDefault(){}});
assert.equal(output.hidden,false);
const targetInput=host.querySelectorAll('[data-cp]').find(n=>n.dataset.cp==='target');targetInput.value='525';host.listeners.input({target:targetInput});timers.pop()();assert(targetOutput.innerHTML.includes('value="525"'));nodes.get('cpExample').onclick();
const snapshot=JSON.parse(fs.readFileSync('desktop/assets/demo-market-snapshot.json','utf8'));context.VisionCPPage.acceptQuotes(snapshot.items,'NA');assert(output.innerHTML.includes('124.85B'));assert(output.innerHTML.includes('Break-even'));assert(output.innerHTML.includes('data-frontier="50"'));
const income=host.querySelectorAll('[data-cp]').find(n=>n.dataset.cp==='income');assert(income);income.value='500000';host.listeners.input({target:income});timers.pop()();assert(output.innerHTML.includes('A longer commitment'));assert(output.innerHTML.includes('Time to recover the investment'));
income.value='-1';host.listeners.input({target:income});timers.pop()();assert(output.innerHTML.includes('Check the highlighted'));assert(nodes.get('cpError').textContent.includes('Previous results are hidden'));
nodes.get('cpExample').onclick();nodes.get('cpClear').onclick();assert(output.innerHTML.includes('Enter your byproducts'));assert(output.innerHTML.includes('0 complete exchanges'));
nodes.get('cpExample').onclick();assert(output.innerHTML.includes('45,200'));assert(output.innerHTML.includes('117.32B'));
host.listeners.click({target:{closest:selector=>selector==='[data-frontier]'?{dataset:{frontier:'50'}}:null}});assert(output.innerHTML.includes('Custom split · the plan'));assert(output.innerHTML.includes('541 CP'));
host.listeners.click({target:{closest:selector=>selector==='[data-cp-solve]'?{dataset:{cpSolve:'90'}}:null}});assert(output.innerHTML.includes('Payback fits your horizon'));
const originalMarkup=output.innerHTML;host.listeners.input({target:{hasAttribute:name=>name==='data-cp-elapsed',value:'30',dataset:{}}});assert.equal(nodes.get('cpSimDay').textContent,'30');assert.equal(output.innerHTML,originalMarkup);
storage.set('vision.craft.workspace.v1','timers');storage.set('vision.craft.roadmap.v1',JSON.stringify({goals:{x:1}}));nodes.get('cpNativeExport').onclick();
assert(exported,'the native export must create a blob');const envelope=JSON.parse(exported.text);
assert.equal(envelope.schema,'bdo-vision-planner-state/v1');assert.equal(envelope.data['vision.craft.workspace.v1'],'timers');assert.equal(envelope.data['vision.craft.roadmap.v1'].goals.x,1);assert.equal(envelope.data['vision-cp-plan-v1'].counts.catalyst,750000);
console.log('Actual shipped CP page boots; scenario edits, invalid inputs, stock reset, target allocation, graph interactions and the native-state export render correctly');
