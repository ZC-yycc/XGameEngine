//! 同一个 impl 同时生成签名和调用桩。未标记的方法永远不进入目录。
use proc_macro2::TokenStream;
use quote::quote;
use syn::{spanned::Spanned, FnArg, ImplItem, ItemImpl, Pat, ReturnType, Type};

pub(super) fn expand(mut block: ItemImpl) -> syn::Result<TokenStream> {
    if block.trait_.is_some() || !block.generics.params.is_empty() {
        return Err(syn::Error::new(block.span(), "反射需要具体类型的固有 impl"));
    }
    let ty = &block.self_ty;
    let mut entries = Vec::new();
    for item in &mut block.items {
        let ImplItem::Fn(method) = item else { continue };
        let Some(index) = method
            .attrs
            .iter()
            .position(|a| a.path().is_ident("xgc_function"))
        else {
            continue;
        };
        let attr = method.attrs.remove(index);
        let mut access = Vec::new();
        if !matches!(attr.meta, syn::Meta::Path(_)) {
            attr.parse_nested_meta(|meta| {
                let flag = if meta.path.is_ident("script") {
                    quote!(Script)
                } else if meta.path.is_ident("editor") {
                    quote!(Editor)
                } else if meta.path.is_ident("agent") {
                    quote!(Agent)
                } else if meta.path.is_ident("event") {
                    quote!(Event)
                } else {
                    return Err(meta.error("未知的函数开放范围"));
                };
                access.push(quote!(::xgc_reflect::MethodAccess::#flag));
                Ok(())
            })?;
        }
        let sig = &method.sig;
        let receiver = sig
            .receiver()
            .filter(|r| r.reference.is_some() && r.colon_token.is_none());
        let Some(receiver) = receiver else {
            return Err(syn::Error::new(sig.span(), "需要 &self 或 &mut self"));
        };
        if sig.asyncness.is_some()
            || sig.unsafety.is_some()
            || !sig.generics.params.is_empty()
            || sig.variadic.is_some()
        {
            return Err(syn::Error::new(
                sig.span(),
                "反射只支持安全、同步、非泛型的组件方法",
            ));
        }
        let mutable = receiver.mutability.is_some();
        let ident = &sig.ident;
        let mut params = Vec::new();
        let mut args = Vec::new();
        for (i, arg) in sig.inputs.iter().skip(1).enumerate() {
            let FnArg::Typed(arg) = arg else {
                unreachable!()
            };
            let Pat::Ident(pat) = arg.pat.as_ref() else {
                return Err(syn::Error::new(arg.span(), "参数须有独立名字"));
            };
            let param = &pat.ident;
            let ty = &arg.ty;
            params.push(quote!(::xgc_reflect::FieldSchema::from(<#ty as ::xgc_reflect::ReflectValue>::descriptor(stringify!(#param), &Default::default()))));
            args.push(quote!(<#ty as ::xgc_reflect::ReflectValue>::from_value(&args[#i])?));
        }
        let call = quote!(receiver.#ident(#(#args),*));
        let (returns, handler) = match &sig.output {
            ReturnType::Type(_, ret) if !matches!(&**ret,Type::Tuple(t) if t.elems.is_empty()) => (
                quote!(Some(::xgc_reflect::FieldSchema::from(<#ret as ::xgc_reflect::ReflectValue>::descriptor("return", &Default::default())))),
                quote!(Ok(Some(<#ret as ::xgc_reflect::ReflectValue>::to_value(&#call)))),
            ),
            _ => (quote!(None), quote!({#call; Ok(None)})),
        };
        let docs = method.attrs.iter().filter_map(|a| match &a.meta {
            syn::Meta::NameValue(n) if n.path.is_ident("doc") => Some(&n.value),
            _ => None,
        });
        let cfg = method.attrs.iter().filter(|a| a.path().is_ident("cfg"));
        entries.push(quote! {
            #(#cfg)*
            ::xgc_reflect::Method::<#ty>::new(::xgc_reflect::MethodSchema {
                name: stringify!(#ident).into(),
                summary: concat!(#(#docs, "\n"),*).trim().to_owned(),
                mutable: #mutable,
                parameters: vec![#(#params),*],
                returns: #returns,
                access: vec![#(#access),*],
            }, |receiver, args| { let _ = args; #handler })
        });
    }
    Ok(quote! {
        #block
        impl #ty {
            pub(crate) fn reflected_methods() -> &'static [::xgc_reflect::Method<Self>] {
                static METHODS: ::std::sync::OnceLock<Vec<::xgc_reflect::Method<#ty>>> = ::std::sync::OnceLock::new();
                METHODS.get_or_init(|| vec![#(#entries),*])
            }
        }
    })
}
