use crate::{qjs, Ctx, Error, Result, Value};

/// Rust representation of a JavaScript big int.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
#[repr(transparent)]
pub struct BigInt<'js>(pub(crate) Value<'js>);

impl<'js> BigInt<'js> {
    pub fn from_i64(ctx: Ctx<'js>, v: i64) -> Result<Self> {
        unsafe {
            let v = ctx.handle_exception(qjs::JS_NewBigInt64(ctx.as_ptr(), v))?;
            Ok(BigInt(Value::from_js_value(ctx, v)))
        }
    }

    pub fn from_u64(ctx: Ctx<'js>, v: u64) -> Result<Self> {
        unsafe {
            let v = ctx.handle_exception(qjs::JS_NewBigUint64(ctx.as_ptr(), v))?;
            Ok(BigInt(Value::from_js_value(ctx, v)))
        }
    }

    pub fn to_i64(self) -> Result<i64> {
        unsafe {
            let mut res: i64 = 0;
            if qjs::JS_ToInt64Ext(self.0.ctx.as_ptr(), &mut res, self.0.value) == -1 {
                return Err(Error::Unknown);
            }
            Ok(res)
        }
    }
}

#[cfg(test)]
mod test {
    use crate::*;
    #[test]
    fn from_javascript() {
        test_with(|ctx| {
            let s: BigInt = ctx.eval(format!("{}n", i64::MAX)).unwrap();
            assert_eq!(s.to_i64().unwrap(), i64::MAX);
        })
    }

    #[test]
    fn to_javascript() {
        test_with(|ctx| {
            let bigint = BigInt::from_i64(ctx.clone(), i64::MAX).unwrap();
            let func: Function = ctx
                .eval(format!(
                    "x => {{
                if( x != {}n){{
                    throw 'error'
                }}
            }}",
                    i64::MAX
                ))
                .unwrap();
            func.call::<_, ()>((bigint,)).unwrap();
        })
    }

    #[test]
    fn negative_short_and_wide_bigints() {
        test_with(|ctx| {
            for v in [
                0i64,
                1,
                -1,
                -42,
                i32::MIN as i64,
                i32::MAX as i64,
                i64::MIN,
                i64::MAX,
            ] {
                let bi: BigInt = ctx.eval(format!("{v}n")).unwrap();
                assert_eq!(bi.clone().to_i64().unwrap(), v);
                if unsafe { qjs::JS_VALUE_GET_TAG(bi.0.value) } == qjs::JS_TAG_SHORT_BIG_INT {
                    assert_eq!(unsafe { qjs::JS_VALUE_GET_SHORT_BIG_INT(bi.0.value) }, v);
                }
                let bi2 = BigInt::from_i64(ctx.clone(), v).unwrap();
                assert_eq!(bi2.to_i64().unwrap(), v);
            }
        });
    }
}
