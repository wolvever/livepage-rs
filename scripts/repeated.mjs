// A narrow proof for a single row. Never map a DOM index to a collection:
// filters, ordering and multiple lists can all change the rendered position.
import {parse} from '@babel/parser';

export function rowLiteral(source,start,rendered){
  if(typeof rendered!=='string'||!rendered.trim())return;
  const {program}=parse(source,{sourceType:'module',plugins:['typescript','jsx']});
  function find(node,arrays=new Map(),loop){
    if(!node||!node.type||start<node.start||start>=node.end)return;
    if(node.type==='BlockStatement'||node.type==='Program'){
      arrays=new Map(arrays);
      for(const decl of node.body){
        if(decl.type!=='VariableDeclaration')continue;
        for(const d of decl.declarations){
          if(decl.kind==='const'&&d.init?.type==='ArrayExpression')arrays.set(d.id.name,d.init);
          else arrays.delete(d.id.name);
        }
      }
    }
    if(node.type==='CallExpression'&&node.callee.property?.name==='map'){
      if(loop)return;
      const [fn]=node.arguments;
      if(fn?.type!=='ArrowFunctionExpression'||fn.params[0]?.type!=='Identifier')return;
      const obj=node.callee.object;
      const array=obj.type==='Identifier'?arrays.get(obj.name):obj;
      if(array?.type!=='ArrayExpression')return;
      return find(fn.body,arrays,{param:fn.params[0].name,items:array.elements});
    }
    if(node.type==='JSXElement'&&node.start===start&&loop){
      const kids=node.children.filter(n=>n.type!=='JSXText'||n.value.trim());
      if(kids.length!==1||kids[0].type!=='JSXExpressionContainer')return;
      const expr=kids[0].expression;
      const rows=loop.items.map(item=>{
        if(expr.type==='Identifier'&&expr.name===loop.param)return item;
        if(expr.type!=='MemberExpression'||expr.computed||expr.object.name!==loop.param||
           item?.type!=='ObjectExpression'||item.properties.some(p=>p.type!=='ObjectProperty'||p.computed))return;
        const props=item.properties.filter(p=>(p.key.name??p.key.value)===expr.property.name);
        if(props.length===1)return props[0].value;
      });
      if(!rows.every(v=>v?.type==='StringLiteral'))return;
      const matches=rows.filter(v=>v.value.trim()===rendered);
      return matches.length===1?matches[0]:undefined;
    }
    for(const value of Object.values(node)){
      for(const child of Array.isArray(value)?value:[value]){
        const found=find(child,arrays,loop);
        if(found)return found;
      }
    }
  }
  return find(program);
}
